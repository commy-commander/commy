package chat.commy.tv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun ServerScreen(row: ServerRow, onBack: () -> Unit) {
    val model = LocalModel.current
    LaunchedEffect(row.id) { model.arrive(row.id) }
    DisposableEffect(row.id) { onDispose { model.leaveServer() } }
    val wanted = model.dmWanted
    when {
        wanted != null -> DmScreen(wanted) { model.dmWanted = null }
        model.room != null -> RoomScreen { model.room = null }
        else -> {
            BackHandler { onBack() }
            Box(Modifier.fillMaxSize()) {
                HomeSky()
                Row(Modifier.fillMaxSize().padding(horizontal = 80.dp, vertical = 60.dp), horizontalArrangement = Arrangement.spacedBy(48.dp)) {
                    ChannelList(row, Modifier.width(520.dp).fillMaxHeight().focusGroup())
                    ChannelPane(Modifier.weight(1f).fillMaxHeight().focusGroup())
                }
                if (model.openServer?.id != row.id) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Spinner() }
                SafetyFlow(ReportTarget.Place.Server)
            }
        }
    }
}

@Composable
fun ChannelList(row: ServerRow, modifier: Modifier = Modifier) {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    val server = model.openServer
    Column(modifier, verticalArrangement = Arrangement.spacedBy(28.dp)) {
        RowKey(onClick = { model.showingPeople = !model.showingPeople }) { _ ->
            LetterTile(row.id, server?.name ?: row.name, 80, server?.icon ?: row.icon)
            Column(Modifier.padding(start = 20.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Words(server?.name ?: row.name, 40, weight = FontWeight.Bold, color = Tone.header, lines = 1)
                if (server != null) {
                    Words(if (model.showingPeople) "${server.online} online" else "${server.online} online · See everyone", 26, color = Tone.muted, lines = 1)
                }
            }
        }
        LazyColumn(verticalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)) {
            for (group in server?.groups ?: emptyList()) {
                if (group.name.isNotEmpty()) {
                    item(key = "group:${group.id}") {
                        Words(group.name, 26, weight = FontWeight.SemiBold, color = Tone.muted, modifier = Modifier.padding(start = 24.dp, top = 12.dp))
                    }
                }
                items(group.channels, key = { it.id }) { channel ->
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        val picked = (!model.showingPeople && model.openChannel?.id == channel.id) || model.listening?.id == channel.id
                        ChannelKey(picked, onClick = {
                            if (channel.isVoice) model.room = channel.id else scope.launch { model.open(channel) }
                        }) { focused ->
                            ChannelLabel(channel, model.listening?.id == channel.id, server?.emojis ?: emptyList(), focused, picked)
                        }
                        if (channel.isVoice && channel.voiceUsers.isNotEmpty()) VoiceRoster(channel)
                    }
                }
            }
        }
    }
}

@Composable
fun ChannelKey(picked: Boolean, onClick: () -> Unit, content: @Composable (Boolean) -> Unit) {
    Pressable(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().height(76.dp),
        still = if (picked) Tone.section else Color.Transparent,
        gradient = true,
        scale = 1.03f,
    ) { focused ->
        Box(Modifier.fillMaxSize().padding(horizontal = 28.dp), contentAlignment = Alignment.CenterStart) { content(focused) }
    }
}

object ChannelWords {
    fun glyph(channel: ChannelInfo, run: WatchRun?): String = when {
        !channel.isVoice -> "hash"
        run != null -> if (run.listen) "headphones" else "play"
        channel.activityChannel == null -> "speaker"
        channel.activityChannel["kind"]?.text == "listen" -> "headphones"
        else -> "film"
    }

    fun count(channel: ChannelInfo, run: WatchRun?, here: Boolean): String {
        val people = channel.voiceUsers.size
        return when {
            here -> "You're here"
            people == 0 -> ""
            run != null -> "$people ${if (run.listen) "listening" else "watching"}"
            else -> "$people here"
        }
    }
}

@Composable
fun ChannelLabel(channel: ChannelInfo, here: Boolean, emojis: List<EmojiInfo>, focused: Boolean, picked: Boolean) {
    val run = WatchRun.of(channel.activity, channel.mediaWatch)
    val ink = when {
        focused -> Color.White
        picked -> Tone.header
        else -> Tone.text
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(18.dp)) {
        Box(Modifier.width(36.dp), contentAlignment = Alignment.Center) { Glyph(ChannelWords.glyph(channel, run), 30, ink) }
        Box(Modifier.weight(1f)) {
            NameText(channel.name, emojis, 32, 40, if (focused) FontWeight.SemiBold else FontWeight.Medium, ink)
        }
        if (channel.isVoice) Words(ChannelWords.count(channel, run, here), 26, color = ink, lines = 1)
    }
}

@Composable
fun VoiceRoster(channel: ChannelInfo) {
    val most = 6
    Column(Modifier.padding(start = 82.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        channel.voiceUserIds.zip(channel.voiceUsers).take(most).forEach { (id, name) ->
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Face(id, name, 40)
                Words(name, 26, lines = 1)
            }
        }
        if (channel.voiceUsers.size > most) Words("and ${channel.voiceUsers.size - most} more", 24, color = Tone.muted)
    }
}

@Composable
fun PersonLabel(id: String, name: String, detail: String, lit: Boolean = false, dim: Boolean = false) {
    Row(Modifier.height(68.dp).alpha(if (dim) 0.55f else 1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(22.dp)) {
        Face(id, name, 68, lit)
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Words(name, 30, weight = FontWeight.SemiBold, color = Tone.header, lines = 1)
            if (detail.isNotEmpty()) Words(detail, 24, color = if (lit) Tone.live else Tone.muted, lines = 1)
        }
    }
}

object MemberParts {
    data class Part(val title: String, val people: List<MemberInfo>)

    fun rooms(server: ServerInfo): Map<String, String> {
        val rooms = mutableMapOf<String, String>()
        for (channel in server.channels.filter { it.isVoice }) for (user in channel.voiceUserIds) rooms[user] = channel.name
        return rooms
    }

    fun parts(server: ServerInfo, rooms: Map<String, String>): List<Part> {
        val sorted = server.members.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
        return listOf(
            Part("In voice", sorted.filter { rooms[it.id] != null }),
            Part("Online", sorted.filter { rooms[it.id] == null && it.online }),
            Part("Offline", sorted.filter { rooms[it.id] == null && !it.online }),
        ).filter { it.people.isNotEmpty() }
    }

    fun words(person: MemberInfo, rooms: Map<String, String>, blocked: Set<String>): String {
        if (blocked.contains(person.id)) return "Blocked"
        rooms[person.id]?.let { return "In $it" }
        if (!person.customStatus.isNullOrEmpty()) return person.customStatus
        return when (person.presence) {
            "idle" -> "Away"
            "do_not_disturb" -> "Do not disturb"
            else -> ""
        }
    }
}

@Composable
fun MembersPane(server: ServerInfo, modifier: Modifier = Modifier) {
    val model = LocalModel.current
    val rooms = MemberParts.rooms(server)
    Column(
        modifier.background(Tone.pane, RoundedCornerShape(28.dp)).padding(horizontal = 48.dp, vertical = 40.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Glyph("people", 38, Tone.header)
            Words("People", 38, weight = FontWeight.Bold, color = Tone.header)
        }
        Words("Press someone to message, report or block them", 26, color = Tone.muted)
        LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(bottom = 36.dp)) {
            for (part in MemberParts.parts(server, rooms)) {
                item(key = "part:${part.title}") {
                    Words("${part.title} · ${part.people.size}", 26, weight = FontWeight.SemiBold, color = Tone.muted, modifier = Modifier.padding(start = 18.dp, top = 18.dp))
                }
                items(part.people.chunked(2), key = { pair -> "${part.title}:${pair.first().id}" }) { pair ->
                    Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        for (person in pair) {
                            Box(Modifier.weight(1f)) { MemberRow(server, person, rooms) }
                        }
                        if (pair.size == 1) Spacer(Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

@Composable
private fun MemberRow(server: ServerInfo, person: MemberInfo, rooms: Map<String, String>) {
    val model = LocalModel.current
    val dim = rooms[person.id] == null && !person.online
    val detail = MemberParts.words(person, rooms, model.blocked)
    val mine = person.id == model.me
    val askable = !mine && !person.bot
    RowKey(
        onClick = { if (askable) model.askAbout(ReportTarget(person.id, person.name, ReportTarget.Place.Server, serverId = server.id, canMessage = true)) },
        lit = Tone.raised,
    ) { _ ->
        PersonLabel(person.id, if (mine) "${person.name} (you)" else person.name, detail, dim = dim)
    }
}

@Composable
fun ChannelPane(modifier: Modifier = Modifier) {
    val model = LocalModel.current
    val server = model.openServer
    val channel = model.openChannel
    Box(modifier, contentAlignment = Alignment.Center) {
        when {
            model.showingPeople && server != null -> MembersPane(server, Modifier.fillMaxSize())
            channel != null && channel.holdsMessages -> MessagesPane(channel, Modifier.fillMaxSize())
            server != null -> Words("Pick a channel", 32, color = Tone.muted)
        }
    }
}

@Composable
fun MessagesPane(channel: ChannelInfo, modifier: Modifier = Modifier) {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    var draft by remember(channel.id) { mutableStateOf("") }
    var problem by remember(channel.id) { mutableStateOf<String?>(null) }
    val list = rememberLazyListState()
    val messages = model.messages
    LaunchedEffect(messages.lastOrNull()?.id) {
        if (messages.isNotEmpty()) {
            list.scrollToItem(messages.size - 1)
            delay(400)
            list.scrollToItem(messages.size - 1)
        }
    }
    Column(
        modifier.background(Tone.pane, RoundedCornerShape(28.dp)).padding(horizontal = 48.dp, vertical = 40.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Glyph("hash", 38, Tone.header)
            NameText(channel.name, model.openServer?.emojis ?: emptyList(), 38, 44, FontWeight.Bold, Tone.header)
        }
        if (!channel.topic.isNullOrEmpty()) Words(channel.topic, 26, color = Tone.muted, lines = 2)
        Box(Modifier.weight(1f).fillMaxWidth()) {
            LazyColumn(state = list, verticalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(top = 12.dp, bottom = 36.dp)) {
                items(messages, key = { it.id }) { message ->
                    MessageRow(message, model.me, ServerTargets.of(model.openServer, channel, message))
                }
            }
            if (messages.isEmpty()) Words("No messages yet", 30, color = Tone.muted, modifier = Modifier.align(Alignment.Center))
        }
        problem?.let { Words(it, 26, color = Tone.muted) }
        if (channel.canSend) {
            WordsField("Write a message", draft, { draft = it }) {
                val words = draft
                draft = ""
                scope.launch { problem = model.say(words) }
            }
        }
    }
}

object ServerTargets {
    fun of(server: ServerInfo?, channel: ChannelInfo, message: MessageInfo): ReportTarget? {
        server ?: return null
        if (server.members.firstOrNull { it.id == message.authorId }?.bot == true) return null
        return ReportTarget(message.authorId, message.authorName, ReportTarget.Place.Server, server.id, channel.id, message.id)
    }
}

@Composable
fun RoomScreen(onBack: () -> Unit) {
    val model = LocalModel.current
    var plex by remember { mutableStateOf(false) }
    if (plex) {
        PlexScreen { plex = false }
        return
    }
    BackHandler { onBack() }
    val server = model.openServer
    val channel = server?.channels?.firstOrNull { it.id == model.room }
    Box(Modifier.fillMaxSize()) {
        HomeSky()
        if (server != null && channel != null) {
            Row(Modifier.fillMaxSize().padding(horizontal = 96.dp, vertical = 72.dp), horizontalArrangement = Arrangement.spacedBy(56.dp)) {
                RoomMain(server, channel, Modifier.weight(1f).fillMaxHeight()) { plex = true }
                RoomPeople(server, channel, model.theater.talking, Modifier.width(480.dp).fillMaxHeight())
            }
        } else {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Spinner() }
        }
        if (model.phoneTalkHelp && channel != null) {
            Sheet(
                title = "Talk from your phone",
                message = "This TV has no microphone. Join ${channel.name} in Commy on your phone or computer, and this TV becomes the room's screen while your phone carries your voice.",
                onClose = { model.phoneTalkHelp = false },
                choices = emptyList(),
                cancel = "OK",
            )
        }
    }
}

object RoomWords {
    fun status(screen: Boolean, mic: String?, muted: Boolean): String = when {
        screen -> "This TV is the screen. Your voice is on your phone or computer."
        mic == null -> "You're listening. Your mic is off."
        muted -> "You're muted. $mic is your mic."
        else -> "People can hear you through $mic."
    }

    fun away(elsewhere: Boolean): String =
        if (elsewhere) "You're in this room on your phone or computer. This TV can be the screen."
        else "To talk, join this room on your phone or computer, or press Listen on this TV."

    fun talkKey(mic: String?, muted: Boolean, hasMic: Boolean): Pair<String, String> = when {
        mic != null -> if (muted) "Unmute" to "micOff" else "Mute" to "mic"
        hasMic -> "Talk on this TV" to "mic"
        else -> "Talk from your phone" to "phone"
    }

    fun person(
        user: String,
        me: String?,
        here: Boolean,
        elsewhere: Boolean,
        screenOnly: Boolean,
        speaks: Boolean,
        sharing: Boolean,
        muted: Boolean,
    ): String = when {
        user == me && !here -> if (elsewhere) "On your phone or computer" else ""
        user == me -> if (screenOnly) "Voice elsewhere · Google TV screen" else "On Google TV"
        speaks -> "Talking"
        sharing -> "Sharing a screen"
        muted -> "Mic off"
        else -> ""
    }
}

@Composable
fun RoomMain(server: ServerInfo, channel: ChannelInfo, modifier: Modifier = Modifier, openPlex: () -> Unit) {
    val model = LocalModel.current
    val scope = rememberCoroutineScope()
    val here = model.listening?.id == channel.id
    val screen = here && model.screenOnly
    val elsewhere = !here && model.voiceElsewhere(channel)
    val run = WatchRun.of(channel.activity, channel.mediaWatch)
    val streams = server.screens(channel) + server.cameras(channel)
    Column(modifier) {
        Words(server.name, 28, color = Tone.muted)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(20.dp)) {
            val glyph = when {
                channel.activityChannel == null -> "speaker"
                channel.activityChannel["kind"]?.text == "listen" -> "headphones"
                else -> "film"
            }
            Glyph(glyph, 50, Tone.accentLit)
            NameText(channel.name, server.emojis, 60, 66, FontWeight.Bold, Tone.header)
        }
        if (run == null && streams.isEmpty()) {
            Words(
                "Nothing is on in this room right now. Start something from Plex below, or wait for someone to start Watch together or share a screen.",
                30,
                color = Tone.muted,
                modifier = Modifier.widthIn(max = 820.dp).padding(top = 44.dp),
            )
        } else {
            Words("On in this room", 32, weight = FontWeight.SemiBold, color = Tone.muted, modifier = Modifier.padding(top = 44.dp))
            LazyRow(Modifier.bleed(32.dp), horizontalArrangement = Arrangement.spacedBy(40.dp), contentPadding = PaddingValues(horizontal = 32.dp, vertical = 24.dp)) {
                if (run != null) {
                    item(key = "run") {
                        Tile(onClick = {
                            scope.launch {
                                if (!here) model.listen(channel)
                                model.theater.enter()
                            }
                        }) { _ ->
                            RoomCard(run.source.title(run.listen), if (run.listen) "Press to listen together" else "Press to watch together") {
                                if (run.listen) RecordArt(Modifier.fillMaxSize()) else WatchArt(run)
                            }
                        }
                    }
                }
                items(streams, key = { it.id }) { watch ->
                    Tile(onClick = { scope.launch { model.watch(watch, channel) } }) { _ ->
                        RoomCard(if (watch.feed == Feed.Screen) "${watch.name}'s screen" else "${watch.name}'s camera", "Press to watch full screen") {
                            Box(Modifier.fillMaxSize().background(Tone.raised), contentAlignment = Alignment.Center) {
                                Glyph(if (watch.feed == Feed.Screen) "screen" else "video", 72, Tone.accentLit)
                            }
                        }
                    }
                }
            }
        }
        Spacer(Modifier.weight(1f))
        if (here) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Box(Modifier.size(16.dp).background(Tone.live, CircleShape))
                Words(RoomWords.status(screen, model.mic, model.muted), 30)
            }
        } else {
            Words(RoomWords.away(elsewhere), 30, color = Tone.muted)
        }
        (model.micProblem ?: model.voiceProblem)?.let { Words(it, 28, color = Tone.muted, modifier = Modifier.padding(top = 8.dp)) }
        Row(Modifier.padding(top = 24.dp).height(100.dp), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(24.dp)) {
            when {
                here -> Key(if (screen) "Stop using this TV" else "Leave", "leave") { scope.launch { model.stopListening() } }
                elsewhere -> Key("Use this TV as the screen", "tv") { scope.launch { model.listen(channel) } }
                else -> Key("Listen on this TV", "headphones") { scope.launch { model.listen(channel) } }
            }
            if (run?.listen != true) {
                Key(if (run == null) "Watch from Plex" else "Add from Plex", "film") {
                    scope.launch {
                        if (!here) model.listen(channel)
                        if (model.listening?.id == channel.id) openPlex()
                    }
                }
            }
            if (here && !screen) {
                val (label, glyph) = RoomWords.talkKey(model.mic, model.muted, model.hasMic)
                Key(label, glyph) {
                    scope.launch { if (model.mic == null) model.wantMic() else model.setMuted(!model.muted) }
                }
            }
        }
    }
}

@Composable
fun RoomCard(title: String, hint: String, art: @Composable () -> Unit) {
    Column(Modifier.width(480.dp).padding(start = 16.dp, top = 16.dp, end = 16.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Box(Modifier.width(448.dp).height(226.dp).clip(RoundedCornerShape(20.dp))) { art() }
        Column(Modifier.padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Words(title, 34, weight = FontWeight.Bold, color = Tone.header, lines = 1)
            Words(hint, 26, color = Tone.muted, lines = 1)
        }
    }
}

@Composable
fun RoomPeople(server: ServerInfo, channel: ChannelInfo, talking: List<String>, modifier: Modifier = Modifier) {
    val model = LocalModel.current
    val here = model.listening?.id == channel.id
    val elsewhere = model.voiceElsewhere(channel)
    Column(
        modifier.background(Tone.pane, RoundedCornerShape(28.dp)).padding(horizontal = 32.dp, vertical = 36.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Words(
            if (channel.voiceUsers.isEmpty()) "Nobody is here yet" else "Here now · ${channel.voiceUsers.size}",
            32,
            weight = FontWeight.SemiBold,
            color = Tone.muted,
            modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 6.dp),
        )
        channel.voiceUserIds.zip(channel.voiceUsers).forEachIndexed { at, (user, name) ->
            val speaks = talking.contains(user)
            val words = RoomWords.person(
                user,
                model.me,
                here,
                elsewhere,
                model.screenOnly,
                speaks,
                server.screenShares.any { it.user == user && it.channel == channel.id },
                channel.voiceMuted.getOrElse(at) { false },
            )
            Row(
                Modifier.fillMaxWidth().heightIn(min = 104.dp).background(if (speaks) Tone.raised else Color.Transparent, RoundedCornerShape(24.dp)).padding(horizontal = 20.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(22.dp),
            ) {
                Face(user, name, 72, speaks)
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Words(if (user == model.me) "$name (you)" else name, 32, weight = FontWeight.SemiBold, color = Tone.header, lines = 1)
                    if (words.isNotEmpty()) Words(words, 26, color = if (speaks) Tone.live else Tone.muted, lines = 2)
                }
            }
        }
    }
}
