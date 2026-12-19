package chat.commy.tv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import kotlinx.coroutines.launch

object HomeCard {
    const val WIDTH = 480
    const val HEIGHT = 176
    const val PICTURE = 104
}

@Composable
fun RootView() {
    val model = LocalModel.current
    when (val stage = model.stage) {
        Stage.Starting -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Spinner() }
        is Stage.SignedOut -> SignedOutView(stage.problem)
        is Stage.ShowingCode -> CodeView(stage.code)
        is Stage.Opening -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            HomeSky()
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(32.dp)) {
                Spinner()
                Words(stage.words, 38, color = Tone.header)
            }
        }
        Stage.Ready -> ServersView()
    }
}

@Composable
fun SignedOutView(problem: String?) {
    val model = LocalModel.current
    val first = remember { FocusRequester() }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        HomeSky()
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(40.dp)) {
            StarMark(180)
            Words("Commy", 96, weight = FontWeight.Bold, color = Tone.header, family = Type.display)
            if (problem != null) Words(problem, 30, color = Tone.muted)
            Key("Sign in", modifier = Modifier.focusRequester(first)) { model.beginSignIn() }
        }
    }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
}

fun qrBitmap(text: String, size: Int = 360): ImageBitmap {
    val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size, mapOf(EncodeHintType.MARGIN to 3, EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M))
    val pixels = IntArray(matrix.width * matrix.height) { at ->
        if (matrix.get(at % matrix.width, at / matrix.width)) 0xFF0B0E24.toInt() else 0xFFFFFFFF.toInt()
    }
    return android.graphics.Bitmap.createBitmap(pixels, matrix.width, matrix.height, android.graphics.Bitmap.Config.ARGB_8888).asImageBitmap()
}

@Composable
fun CodeView(code: SignInCode) {
    val model = LocalModel.current
    BackHandler { model.cancelSignIn() }
    val qr = remember(code.approvalAddress) { qrBitmap(code.approvalAddress) }
    val shown = remember(code.approvalAddress) { code.approvalAddress.substringAfter("://").substringBefore("?") }
    val spaced = remember(code.userCode) { if (code.userCode.length == 8 && '-' !in code.userCode) code.userCode.chunked(4).joinToString("-") else code.userCode }
    Box(Modifier.fillMaxSize()) {
        HomeSky()
        Row(Modifier.padding(horizontal = 96.dp, vertical = 64.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(20.dp)) {
            StarMark(68)
            Words("Commy", 42, weight = FontWeight.Bold, color = Tone.header)
        }
        Row(
            Modifier.fillMaxWidth().padding(top = 300.dp),
            horizontalArrangement = Arrangement.spacedBy(80.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Image(qr, contentDescription = "Sign-in QR code", modifier = Modifier.size(360.dp).clip(RoundedCornerShape(24.dp)), filterQuality = FilterQuality.None)
            Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
                Words("Sign in with your phone", 56, weight = FontWeight.Bold, color = Tone.header)
                Words("Scan the code, or go to", 34, color = Tone.muted)
                Words(shown, 38, weight = FontWeight.SemiBold, color = Tone.header)
                Words(spaced, 72, weight = FontWeight.Bold, color = Tone.header, family = androidx.compose.ui.text.font.FontFamily.Monospace)
            }
        }
        Words(
            "Approve it in Commy on your phone or computer. Nothing to type on the TV.",
            28,
            color = Tone.muted,
            modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 96.dp),
        )
    }
}

@Composable
private fun Heading(words: String, top: Int) {
    Words(words, 34, weight = FontWeight.SemiBold, color = Tone.muted, modifier = Modifier.padding(top = top.dp))
}

@Composable
fun ServersView() {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    var server by remember { mutableStateOf<ServerRow?>(null) }
    var dm by remember { mutableStateOf<DmThread?>(null) }
    var account by remember { mutableStateOf(false) }
    val chosen = server
    val talking = dm
    when {
        chosen != null -> ServerScreen(chosen) { server = null }
        talking != null -> DmScreen(talking) { dm = null }
        else -> {
            LaunchedEffect(Unit) { model.refreshLive() }
            val opening = remember { FocusRequester() }
            var settled by remember { mutableStateOf(false) }
            val openOn = when {
                model.live.isNotEmpty() -> HomeStart.Live
                model.servers.isNotEmpty() -> HomeStart.Server
                else -> HomeStart.Account
            }
            LaunchedEffect(openOn) {
                if (settled) return@LaunchedEffect
                withFrameNanos { }
                runCatching { opening.requestFocus() }
            }
            Box(Modifier.fillMaxSize().onPreviewKeyEvent { if (it.type == KeyEventType.KeyDown) settled = true; false }) {
                HomeSky()
                LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 96.dp, vertical = 64.dp)) {
                    item {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(20.dp), modifier = Modifier.fillMaxWidth()) {
                            StarMark(68)
                            Words("Commy", 42, weight = FontWeight.Bold, color = Tone.header)
                            Spacer(Modifier.weight(1f))
                            Pill(onClick = { account = true }, modifier = Modifier.startsHere(openOn == HomeStart.Account, opening)) { _ ->
                                Row(
                                    Modifier.height(72.dp).padding(start = 8.dp, end = 28.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(18.dp),
                                ) {
                                    Face(model.me ?: "", model.myName ?: "?", 56)
                                    Words(model.myName ?: "Account", 30, weight = FontWeight.SemiBold, color = Color.Unspecified)
                                }
                            }
                        }
                    }
                    if (model.live.isNotEmpty()) {
                        item { Heading("Happening now", 44) }
                        item {
                            LazyRow(Modifier.bleed(96.dp), horizontalArrangement = Arrangement.spacedBy(40.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 96.dp, vertical = 24.dp)) {
                                itemsIndexed(model.live, key = { _, it -> it.id }) { at, live ->
                                    Tile(onClick = {
                                        model.pendingChannel = live.channel.id
                                        server = live.server
                                    }, modifier = Modifier.startsHere(at == 0 && openOn == HomeStart.Live, opening)) { LiveCard(live, model.listening?.id == live.channel.id) }
                                }
                            }
                        }
                    }
                    item { Heading("Your servers", if (model.live.isEmpty()) 56 else 24) }
                    if (model.servers.isEmpty()) {
                        item { Words("No servers yet. Join one from Commy on your phone or computer.", 30, color = Tone.muted, modifier = Modifier.padding(top = 24.dp)) }
                    }
                    item {
                        LazyRow(Modifier.bleed(96.dp), horizontalArrangement = Arrangement.spacedBy(40.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 96.dp, vertical = 24.dp)) {
                            itemsIndexed(model.servers, key = { _, it -> it.id }) { at, row ->
                                Tile(onClick = { server = row }, modifier = Modifier.startsHere(at == 0 && openOn == HomeStart.Server, opening)) {
                                    Row(
                                        Modifier.width(HomeCard.WIDTH.dp).height(HomeCard.HEIGHT.dp).padding(28.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(24.dp),
                                    ) {
                                        LetterTile(row.id, row.name, HomeCard.PICTURE, row.icon)
                                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                            Words(row.name, 32, weight = FontWeight.SemiBold, color = Tone.header, lines = 2)
                                            Words(if (row.memberCount == 1) "1 member" else "${row.memberCount} members", 26, color = Tone.muted)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (model.dmThreads.isNotEmpty()) {
                        item { Heading("Direct messages", 24) }
                        item {
                            LazyRow(Modifier.bleed(96.dp), horizontalArrangement = Arrangement.spacedBy(40.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 96.dp, vertical = 24.dp)) {
                                items(model.dmThreads, key = { it.id }) { thread ->
                                    Tile(onClick = { dm = thread }) { DmTile(thread) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if (account) {
        Sheet(
            title = "Signed in as ${model.myName ?: "you"}",
            onClose = { account = false },
            choices = listOf(
                Choice(if (model.sounds.clicksOn) "Turn off click sounds" else "Turn on click sounds") { model.sounds.setClicks(!model.sounds.clicksOn) },
                Choice("Sign out", danger = true) { scope.launch { model.signOut() } },
            ),
        )
    }
    model.watching?.let { StreamScreen(it) }
    if (model.theater.open) TheaterScreen()
}

private enum class HomeStart { Live, Server, Account }

private fun Modifier.startsHere(here: Boolean, opening: FocusRequester): Modifier = if (here) focusRequester(opening) else this

@Composable
fun DmTile(thread: DmThread) {
    Row(
        Modifier.width(HomeCard.WIDTH.dp).height(HomeCard.HEIGHT.dp).padding(28.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(22.dp),
    ) {
        Face(thread.user, thread.name, HomeCard.PICTURE)
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Words(thread.name, 32, weight = FontWeight.SemiBold, color = Tone.header, lines = 1)
            Words(thread.lastMessage.ifEmpty { "No messages yet" }, 26, color = Tone.muted, lines = 2)
        }
    }
}

@Composable
fun LiveCard(item: LiveItem, here: Boolean) {
    val people = item.channel.voiceUsers.size
    val kind = item.kind
    val badge = when (kind) {
        is LiveItem.Kind.Watching -> if (kind.listen) "Listen together" else "Watch together"
        is LiveItem.Kind.Screen -> "Screen share"
        LiveItem.Kind.Voice -> "Voice"
    }
    val title = when (kind) {
        is LiveItem.Kind.Watching -> kind.title
        is LiveItem.Kind.Screen -> "${kind.name}'s screen"
        LiveItem.Kind.Voice -> item.channel.name
    }
    val detail = when {
        here && kind == LiveItem.Kind.Voice -> "${item.server.name} · You're in this room"
        here -> "${item.channel.name} · You're in this room"
        kind is LiveItem.Kind.Watching -> "${item.channel.name} · $people ${if (kind.listen) "listening" else "watching"}"
        kind is LiveItem.Kind.Screen -> "${item.channel.name} · $people here"
        else -> "${item.server.name} · $people here"
    }
    Column(Modifier.width(560.dp).height(400.dp).padding(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        Box(Modifier.width(528.dp).height(236.dp).clip(RoundedCornerShape(20.dp))) {
            LiveArt(item)
            Box(
                Modifier.padding(16.dp).background(if (kind is LiveItem.Kind.Watching) Tone.accentStrong else Tone.night, CircleShape)
                    .padding(horizontal = 18.dp, vertical = 6.dp),
            ) { Words(badge, 24, weight = FontWeight.SemiBold, color = Color.White) }
        }
        Column(Modifier.padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Words(title, 36, weight = FontWeight.Bold, color = Tone.header, lines = 1)
            Words(detail, 28, color = Tone.muted, lines = 1)
        }
    }
}

@Composable
private fun LiveArt(item: LiveItem) {
    when (val kind = item.kind) {
        is LiveItem.Kind.Watching -> {
            val run = WatchRun.of(item.channel.activity, item.channel.mediaWatch)
            if (kind.listen) RecordArt() else if (run != null) WatchArt(run) else Dusk()
        }
        is LiveItem.Kind.Screen -> Box(Modifier.fillMaxSize().background(Tone.raised), contentAlignment = Alignment.Center) {
            Column(
                Modifier.width(400.dp).height(170.dp).background(Tone.pane, RoundedCornerShape(14.dp)).padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                listOf(180 to Tone.accentLit, 320 to Color(0xFF3D467C), 260 to Color(0xFF3D467C), 300 to Tone.orchid).forEach { (wide, color) ->
                    Box(Modifier.width(wide.dp).height(14.dp).background(color, CircleShape))
                }
            }
        }
        LiveItem.Kind.Voice -> Box(Modifier.fillMaxSize().background(Tone.raised), contentAlignment = Alignment.Center) {
            Row(horizontalArrangement = Arrangement.spacedBy(28.dp)) {
                item.channel.voiceUserIds.zip(item.channel.voiceUsers).take(3).forEach { (id, name) -> Face(id, name, 120) }
            }
        }
    }
}

@Composable
fun RecordArt(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxSize().background(Tone.record), contentAlignment = Alignment.Center) {
        Box(Modifier.size(150.dp).background(Tone.night, CircleShape))
        Box(Modifier.size(56.dp).background(Tone.header, CircleShape))
    }
}

@Composable
fun WatchArt(run: WatchRun) {
    val plex = LocalModel.current.plex
    var picture by remember(run.id) { mutableStateOf<String?>(null) }
    LaunchedEffect(run.id, plex.link) { picture = plex.picture(run.source) }
    Box(Modifier.fillMaxSize()) {
        Dusk()
        picture?.let { NetPicture(it, Modifier.fillMaxSize()) }
    }
}

@Composable
fun NetPicture(url: String, modifier: Modifier = Modifier, fit: Boolean = false) {
    coil3.compose.AsyncImage(
        model = url,
        contentDescription = null,
        modifier = modifier,
        contentScale = if (fit) androidx.compose.ui.layout.ContentScale.Fit else androidx.compose.ui.layout.ContentScale.Crop,
    )
}
