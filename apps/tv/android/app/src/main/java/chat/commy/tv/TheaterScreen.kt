package chat.commy.tv

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

enum class MorePage(val title: String) { Main("More"), Quality("Quality"), Audio("Audio"), Subtitles("Subtitles") }

object TheaterWords {
    const val SEEK_SECONDS = 10.0
    const val YOUTUBE_TV = "com.google.android.youtube.tv"

    fun clock(seconds: Double): String {
        val whole = maxOf(0, seconds.toInt())
        val hours = whole / 3600
        val minutes = (whole % 3600) / 60
        val rest = whole % 60
        return if (hours > 0) "%d:%02d:%02d".format(hours, minutes, rest) else "%d:%02d".format(minutes, rest)
    }

    fun status(room: WatchRoom?, ready: Boolean): String {
        room ?: return ""
        if (room.playback.held) return "Waiting for someone's picture to catch up"
        if (ready && !room.playback.playing) return "Paused"
        room.queue.firstOrNull()?.let { return "Next: ${it.label(room.run.listen)}" }
        return if (room.run.listen) "Listen together" else "Watch together"
    }

    fun youtubeLink(video: String): Uri = Uri.parse("https://www.youtube.com/watch?v=$video")
}

@Composable
fun TheaterScreen() {
    val model = LocalModel.current
    val theater = model.theater
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var chrome by remember { mutableStateOf(true) }
    var pressed by remember { mutableLongStateOf(0L) }
    var upNext by remember { mutableStateOf(false) }
    var more by remember { mutableStateOf<MorePage?>(null) }
    var people by remember { mutableStateOf(false) }
    var plex by remember { mutableStateOf<Boolean?>(null) }
    var removing by remember { mutableStateOf<QueuedWatch?>(null) }
    val room = theater.room
    val listening = room?.run?.listen ?: false
    val playing = room?.playback?.playing ?: false
    val panel = upNext || people || more != null
    val hides = theater.stage == Theater.Stage.Ready && playing && !listening && !panel
    val shown = chrome || !hides
    val playKey = remember { FocusRequester() }
    val wakeKey = remember { FocusRequester() }
    val showsVideo = !listening && theater.stage == Theater.Stage.Ready

    fun press() {
        chrome = true
        pressed = System.nanoTime()
    }

    fun seek(by: Double) {
        if (theater.canControl) theater.move(by)
        press()
    }

    DisposableEffect(showsVideo) {
        model.sounds.overVideo(showsVideo)
        onDispose { model.sounds.overVideo(false) }
    }
    DisposableEffect(Unit) { onDispose { theater.close() } }
    LaunchedEffect(pressed, hides) {
        delay(5_000)
        if (hides) chrome = false
    }
    LaunchedEffect(shown) {
        runCatching { if (shown) playKey.requestFocus() else wakeKey.requestFocus() }
    }
    val current = plex
    if (current != null) {
        PlexScreen(connectOnly = current) { plex = null }
        return
    }
    BackHandler {
        when {
            more != null -> more = if (more == MorePage.Main) null else MorePage.Main
            upNext -> upNext = false
            people -> people = false
            else -> theater.close()
        }
    }
    Box(
        Modifier.fillMaxSize().background(Color.Black).focusProperties { onExit = { cancelFocusChange() } }.focusGroup().onPreviewKeyEvent { event ->
            if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
            when (event.key) {
                Key.MediaPlayPause, Key.MediaPlay, Key.MediaPause -> {
                    theater.togglePlay()
                    press()
                    true
                }
                Key.MediaFastForward -> {
                    seek(TheaterWords.SEEK_SECONDS)
                    true
                }
                Key.MediaRewind -> {
                    seek(-TheaterWords.SEEK_SECONDS)
                    true
                }
                else -> {
                    if (shown) pressed = System.nanoTime()
                    false
                }
            }
        },
    ) {
        if (listening) {
            Box(Modifier.fillMaxSize().background(Brush.radialGradient(listOf(Color(0xFF2A2560), Tone.night), center = Offset(576f, 486f), radius = 900f)))
        } else {
            AndroidView(
                factory = {
                    PlayerView(it).apply {
                        useController = false
                        resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
                        setShutterBackgroundColor(android.graphics.Color.BLACK)
                        isFocusable = false
                    }
                },
                update = { view -> if (view.player !== theater.player) view.player = theater.player },
                modifier = Modifier.fillMaxSize(),
            )
        }
        Centre(theater, listening, openPlex = { plex = true }, openYoutube = { video ->
            val app = Intent(Intent.ACTION_VIEW, TheaterWords.youtubeLink(video)).setPackage(TheaterWords.YOUTUBE_TV)
            runCatching { context.startActivity(app) }.recoverCatching { context.startActivity(Intent(Intent.ACTION_VIEW, TheaterWords.youtubeLink(video))) }
        })
        if (!shown) {
            Box(
                Modifier
                    .fillMaxSize()
                    .focusRequester(wakeKey)
                    .onKeyEvent { event ->
                        if (event.type != KeyEventType.KeyDown) return@onKeyEvent false
                        when (event.key) {
                            Key.DirectionLeft -> seek(-TheaterWords.SEEK_SECONDS)
                            Key.DirectionRight -> seek(TheaterWords.SEEK_SECONDS)
                            else -> press()
                        }
                        true
                    }
                    .focusable(),
            )
        }
        AnimatedVisibility(shown, enter = fadeIn(), exit = fadeOut()) {
            Chrome(
                theater = theater,
                listening = listening,
                playing = playing,
                panel = panel,
                playKey = playKey,
                seek = ::seek,
                onPlay = { theater.togglePlay() },
                onUpNext = { upNext = true },
                onMore = { more = MorePage.Main },
            )
        }
        SidePanel(upNext) {
            UpNextPanel(theater, listening, onRemove = { if (theater.mayRemove(it)) removing = it }, onPlex = { plex = false }, onClose = { upNext = false })
        }
        SidePanel(people) { PeoplePanel(theater, listening) { people = false } }
        SidePanel(more != null, width = 720) {
            MorePanel(theater, more ?: MorePage.Main, go = { more = it }, done = { more = null }, showPeople = {
                more = null
                people = true
            })
        }
        removing?.let { item ->
            Sheet(
                title = item.label(listening),
                onClose = { removing = null },
                choices = listOf(Choice("Remove from Up next", danger = true) { theater.remove(item) }),
            )
        }
    }
}

@Composable
private fun BoxScope.SidePanel(visible: Boolean, width: Int = 680, content: @Composable ColumnScope.() -> Unit) {
    val sounds = LocalModel.current.sounds
    LaunchedEffect(visible) { if (visible) sounds.panel(true) }
    DisposableEffect(visible) { onDispose { if (visible) sounds.panel(false) } }
    AnimatedVisibility(
        visible,
        modifier = Modifier.align(Alignment.CenterEnd),
        enter = slideInHorizontally { it },
        exit = slideOutHorizontally { it },
    ) {
        val first = remember { FocusRequester() }
        LaunchedEffect(Unit) { delay(60); runCatching { first.requestFocus() } }
        Column(
            Modifier
                .width(width.dp)
                .fillMaxHeight()
                .background(Tone.pane.copy(alpha = 0.97f))
                .padding(horizontal = 34.dp, vertical = 60.dp)
                .focusRequester(first)
                .focusProperties { onExit = { cancelFocusChange() } }
                .focusRestorer()
                .focusGroup(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            content = content,
        )
    }
}

@Composable
private fun Centre(theater: Theater, listening: Boolean, openPlex: () -> Unit, openYoutube: (String) -> Unit) {
    Box(Modifier.fillMaxSize().padding(bottom = 180.dp), contentAlignment = Alignment.Center) {
        when (val stage = theater.stage) {
            Theater.Stage.Idle -> if (theater.room == null) Words("Waiting for the next one", 34, color = Tone.muted) else Spinner()
            Theater.Stage.Loading -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(24.dp)) {
                Spinner()
                Words("Getting it ready", 30, color = Tone.muted)
            }
            Theater.Stage.Ready -> if (listening) Record()
            is Theater.Stage.Problem -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(28.dp)) {
                Note("This one can't play here", stage.words)
                stage.detail?.let { Words(it, 26, color = Tone.muted, align = TextAlign.Center) }
                if (stage.lowerHelps) Key("Try ${PlaybackWords.LOWER_QUALITY}", "play") { theater.tryLowerQuality() }
            }
            Theater.Stage.PlexSignIn -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(28.dp)) {
                Note("Plex isn't connected yet", "This one plays from Plex. Connect Plex once and it works on this Google TV from then on.")
                Key("Connect Plex", "qr") { openPlex() }
            }
            is Theater.Stage.Youtube -> Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(28.dp)) {
                Note("This one plays on YouTube", "Commy can't show YouTube videos inside the app. You still hear everyone, and the picture comes back with the next video.")
                Key("Open in YouTube", "tv") { openYoutube(stage.video) }
            }
        }
    }
}

@Composable
private fun Note(title: String, words: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(18.dp)) {
        Words(title, 56, weight = FontWeight.Bold, color = Tone.header, align = TextAlign.Center)
        Words(words, 32, align = TextAlign.Center, modifier = Modifier.widthIn(max = 1100.dp))
    }
}

@Composable
private fun Record() {
    Box(Modifier.size(400.dp).clip(RoundedCornerShape(36.dp)).background(Tone.record), contentAlignment = Alignment.Center) {
        Box(Modifier.size(240.dp).background(Tone.night, CircleShape))
        Box(Modifier.size(90.dp).background(Tone.header, CircleShape))
    }
}

@Composable
private fun Chrome(
    theater: Theater,
    listening: Boolean,
    playing: Boolean,
    panel: Boolean,
    playKey: FocusRequester,
    seek: (Double) -> Unit,
    onPlay: () -> Unit,
    onUpNext: () -> Unit,
    onMore: () -> Unit,
) {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    val room = theater.room
    Box(Modifier.fillMaxSize()) {
        if (!listening) {
            Box(Modifier.fillMaxWidth().height(260.dp).background(Brush.verticalGradient(listOf(Color(0xCC0A0B1C), Color.Transparent))))
            Box(
                Modifier.fillMaxWidth().height(560.dp).align(Alignment.BottomCenter)
                    .background(Brush.verticalGradient(0f to Color.Transparent, 0.7f to Color(0xF50A0B1C))),
            )
        }
        Column(Modifier.fillMaxSize().padding(horizontal = 80.dp, vertical = 60.dp).focusProperties { canFocus = !panel }) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top) {
                Capsule {
                    Glyph(if (listening) "headphones" else "play", 26, Tone.header)
                    Words(model.listening?.name ?: "", 28, weight = FontWeight.SemiBold, color = Tone.header, lines = 1)
                }
                Spacer(Modifier.weight(1f))
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    WatchersPill(theater, listening)
                    theater.talkingName?.let { name ->
                        Capsule {
                            Box(Modifier.size(16.dp).background(Tone.live, CircleShape))
                            Words("$name is talking", 28, color = Tone.header)
                        }
                    }
                }
            }
            Spacer(Modifier.weight(1f))
            Column(verticalArrangement = Arrangement.spacedBy(22.dp)) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Words(room?.run?.title ?: "", 64, weight = FontWeight.Bold, color = Color.White, lines = 1)
                    Words(TheaterWords.status(room, theater.stage == Theater.Stage.Ready), 32)
                }
                Scrubber(theater, listening, seek)
                Row(Modifier.height(100.dp), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                    Key(
                        if (playing) "Pause for everyone" else "Play for everyone",
                        if (playing) "pause" else "play",
                        modifier = Modifier.focusRequester(playKey),
                        enabled = theater.canControl,
                        onClick = onPlay,
                    )
                    val queued = room?.queue?.size ?: 0
                    Key(if (queued == 0) "Up next" else "Up next · $queued", "list", onClick = onUpNext)
                    if (model.listening != null) {
                        Key("Hear the room", if (model.hearsRoom) "check" else "headphones") { scope.launch { model.toggleHearingRoom() } }
                    }
                    Key("More", "dots", onClick = onMore)
                }
            }
        }
    }
}

@Composable
private fun Capsule(content: @Composable () -> Unit) {
    Row(
        Modifier.height(64.dp).background(Tone.night.copy(alpha = 0.82f), CircleShape).padding(horizontal = 26.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) { content() }
}

@Composable
private fun WatchersPill(theater: Theater, listening: Boolean) {
    val watchers = theater.watchers
    Row(
        Modifier.height(64.dp).background(Tone.night.copy(alpha = 0.82f), CircleShape).padding(start = 10.dp, end = 26.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Box {
            watchers.take(4).forEachIndexed { at, watcher ->
                Face(watcher.id, watcher.name, 48, theater.talking.contains(watcher.id), Modifier.offset(x = (at * 36).dp))
            }
            Spacer(Modifier.width((48 + maxOf(0, watchers.take(4).size - 1) * 36).dp))
        }
        Words("${watchers.size} ${if (listening) "listening" else "watching"}", 28, weight = FontWeight.SemiBold, color = Tone.header)
    }
}

@Composable
private fun Scrubber(theater: Theater, listening: Boolean, seek: (Double) -> Unit) {
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val length = theater.length
    val share = length?.let { (theater.time / it).coerceIn(0.0, 1.0) } ?: 0.0
    Row(
        Modifier
            .fillMaxWidth()
            .height(56.dp)
            .onKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown || !theater.canControl) return@onKeyEvent false
                when (event.key) {
                    Key.DirectionLeft -> { seek(-TheaterWords.SEEK_SECONDS); true }
                    Key.DirectionRight -> { seek(TheaterWords.SEEK_SECONDS); true }
                    else -> false
                }
            }
            .focusProperties { canFocus = theater.canControl }
            .focusable(interactionSource = interaction),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        Words(TheaterWords.clock(theater.time), 28, weight = FontWeight.Medium, color = Tone.header)
        Canvas(Modifier.weight(1f).height(if (focused) 18.dp else 12.dp)) {
            val bar = size.height
            drawRoundRect(Tone.text.copy(alpha = 0.28f), cornerRadius = CornerRadius(bar / 2))
            drawRoundRect(if (listening) Tone.orchid else Tone.accentLit, size = Size(size.width * share.toFloat(), bar), cornerRadius = CornerRadius(bar / 2))
            if (focused) drawCircle(Color.White, radius = bar * 1.3f, center = Offset(size.width * share.toFloat(), bar / 2))
        }
        Words(length?.let(TheaterWords::clock) ?: "--:--", 28, weight = FontWeight.Medium, color = Tone.header)
    }
}

@Composable
private fun PanelTitle(words: String) {
    Words(words, 44, weight = FontWeight.Bold, color = Tone.header, modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 12.dp))
}

@Composable
private fun ColumnScope.UpNextPanel(theater: Theater, listening: Boolean, onRemove: (QueuedWatch) -> Unit, onPlex: () -> Unit, onClose: () -> Unit) {
    PanelTitle("Up next")
    val room = theater.room
    if (room != null) {
        QueueRow(room.run.title, "Playing now", true, room.run.source, listening)
        LazyColumn(Modifier.weight(1f, fill = false), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            items(room.queue, key = { it.slot }) { item ->
                RowKey(onClick = { onRemove(item) }) { _ ->
                    QueueRow(item.label(room.run.listen), "Added by ${theater.nameOf(item.by)}", false, item.source, listening)
                }
            }
        }
        if (room.queue.isEmpty()) {
            Words(
                if (theater.takesPlex) "Nothing is lined up yet." else "Nothing is lined up. Add more from Commy on a phone or computer.",
                28,
                color = Tone.muted,
                modifier = Modifier.padding(14.dp),
            )
        }
    }
    Spacer(Modifier.weight(1f))
    Row(Modifier.padding(horizontal = 14.dp), horizontalArrangement = Arrangement.spacedBy(20.dp)) {
        if (theater.takesPlex) Key("Add from Plex", "plus", onClick = onPlex)
        Key("Close", "close", onClick = onClose)
    }
}

@Composable
private fun QueueRow(title: String, detail: String, lit: Boolean, source: WatchSource, listening: Boolean) {
    Row(Modifier.padding(if (lit) 14.dp else 0.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(20.dp)) {
        Box(Modifier.size(width = 156.dp, height = 88.dp).clip(RoundedCornerShape(16.dp))) { QueueArt(source, lit, listening) }
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Words(detail, 24, weight = if (lit) FontWeight.SemiBold else FontWeight.Normal, color = if (lit) Tone.accentLit else Tone.muted)
            Words(title, 30, weight = FontWeight.SemiBold, color = Tone.header, lines = 2)
        }
    }
}

@Composable
fun QueueArt(source: WatchSource, lit: Boolean, listening: Boolean) {
    val plex = LocalModel.current.plex
    var picture by remember(source) { mutableStateOf<String?>(null) }
    LaunchedEffect(source, plex.link) { picture = plex.picture(source) }
    Box(Modifier.fillMaxSize().background(if (lit) Tone.mainKey else Brush.linearGradient(listOf(Tone.raised, Tone.raised))), contentAlignment = Alignment.Center) {
        Glyph(if (listening) "music" else "play", 32, if (lit) Color.White else Tone.muted)
        picture?.let { NetPicture(it, Modifier.fillMaxSize()) }
    }
}

@Composable
private fun ColumnScope.PeoplePanel(theater: Theater, listening: Boolean, onClose: () -> Unit) {
    val model = LocalModel.current
    val here = model.listeningNow
    val watching = theater.watchers.map { it.id }.toSet()
    val everyone = (here?.voiceUserIds ?: emptyList()).zip(here?.voiceUsers ?: emptyList())
    PanelTitle(if (everyone.isEmpty()) "Who's here" else "Who's here · ${everyone.size}")
    LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items(everyone, key = { it.first }) { (id, name) ->
            val speaks = theater.talking.contains(id)
            val detail = when {
                speaks -> "Talking"
                watching.contains(id) -> if (listening) "Listening" else "Watching"
                else -> "In the room"
            }
            Box(Modifier.padding(14.dp)) { PersonLabel(id, if (id == model.me) "$name (you)" else name, detail, lit = speaks) }
        }
    }
    if (everyone.isEmpty()) Words("Nobody else is in this room right now.", 28, color = Tone.muted, modifier = Modifier.padding(14.dp))
    Key("Close", "close", modifier = Modifier.padding(horizontal = 14.dp), onClick = onClose)
}

@Composable
private fun ColumnScope.MorePanel(theater: Theater, page: MorePage, go: (MorePage) -> Unit, done: () -> Unit, showPeople: () -> Unit) {
    if (page != MorePage.Main) {
        Row(Modifier.padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Glyph("back", 22, Tone.muted)
            Words("More", 24, color = Tone.muted)
        }
    }
    PanelTitle(page.title)
    LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp), contentPadding = PaddingValues(vertical = 12.dp)) {
        item(key = page.name) {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                when (page) {
                    MorePage.Main -> MoreMain(theater, go, done, showPeople)
                    MorePage.Quality -> Theater.qualities.forEach { level ->
                        MoreRow(level.name, level.kbps?.let { "up to ${it / 1000} Mbps" } ?: "As the file is", picked = theater.quality == level.name) { theater.pickQuality(level.name) }
                    }
                    MorePage.Audio -> theater.audio.forEach { track -> MoreRow(track.label, picked = track.picked) { theater.pickAudio(track.id) } }
                    MorePage.Subtitles -> {
                        MoreRow("Off", picked = theater.subtitles.none { it.picked }) { theater.pickSubtitle(0) }
                        theater.subtitles.forEach { track -> MoreRow(track.label, picked = track.picked) { theater.pickSubtitle(track.id) } }
                        Words("Subtitles only change on this TV.", 22, color = Tone.muted, modifier = Modifier.padding(14.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun MoreMain(theater: Theater, go: (MorePage) -> Unit, done: () -> Unit, showPeople: () -> Unit) {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    if (theater.canControl || theater.canSkip) {
        MoreGroup("Playback for everyone")
        if (theater.canControl) {
            MoreRow("Back 30 seconds") { theater.move(-30.0) }
            MoreRow("Ahead 30 seconds") { theater.move(30.0) }
            MoreRow("Start over") { theater.startOver() }
        }
        if (theater.canSkip) MoreRow("Skip to the next one") {
            theater.skip()
            done()
        }
    }
    if (theater.playsPlex || theater.audio.size > 1 || theater.subtitles.isNotEmpty()) {
        MoreGroup("Picture and sound")
        if (theater.playsPlex) MoreRow("Quality", theater.quality, opens = true) { go(MorePage.Quality) }
        if (theater.audio.size > 1) MoreRow("Audio", theater.audio.firstOrNull { it.picked }?.label ?: "", opens = true) { go(MorePage.Audio) }
        if (theater.subtitles.isNotEmpty()) MoreRow("Subtitles", theater.subtitles.firstOrNull { it.picked }?.label ?: "Off", opens = true) { go(MorePage.Subtitles) }
    }
    MoreGroup("Room")
    if (model.listening != null) {
        MoreRow("Hear the room on this TV", picked = model.hearsRoom) { scope.launch { model.toggleHearingRoom() } }
        if (!model.screenOnly) {
            val mic = model.mic
            when {
                mic != null -> MoreRow(if (model.muted) "Unmute my mic" else "Mute my mic", mic) { scope.launch { model.setMuted(!model.muted) } }
                model.hasMic -> MoreRow("Talk on this TV") {
                    done()
                    scope.launch { model.wantMic() }
                }
                else -> MoreRow("Talk from your phone") {
                    done()
                    scope.launch { model.wantMic() }
                }
            }
        }
    }
    MoreRow("Who's here", if (theater.watchers.isEmpty()) null else "${theater.watchers.size}", onClick = showPeople)
    MoreRow("Back to the room") {
        done()
        theater.close()
    }
    if (theater.mine) {
        Spacer(Modifier.height(18.dp))
        RowKey(onClick = {
            done()
            theater.stopForEveryone()
        }) { _ -> Words("Stop for everyone", 28, weight = FontWeight.SemiBold, color = Tone.danger, modifier = Modifier.padding(vertical = 6.dp)) }
    }
}

@Composable
private fun MoreGroup(title: String) {
    Words(title.uppercase(), 20, weight = FontWeight.Bold, color = Tone.accentLit, modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 14.dp))
}

@Composable
private fun MoreRow(title: String, value: String? = null, picked: Boolean = false, opens: Boolean = false, onClick: () -> Unit) {
    RowKey(onClick = onClick) { _ ->
        Words(title, 28, weight = FontWeight.SemiBold, color = Tone.header, lines = 1)
        Spacer(Modifier.weight(1f).width(12.dp))
        if (value != null) Words(value, 26, color = Tone.muted, lines = 1, modifier = Modifier.padding(start = 12.dp))
        if (picked) {
            Box(Modifier.padding(start = 16.dp).size(36.dp).background(Tone.accentStrong, CircleShape), contentAlignment = Alignment.Center) { Glyph("check", 20, Color.White) }
        }
        if (opens) Box(Modifier.padding(start = 16.dp)) { Glyph("next", 22, Tone.muted) }
    }
}
