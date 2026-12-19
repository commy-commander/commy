package chat.commy.tv

import android.content.Context
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import uniffi.commy_tv.TvClient
import uniffi.commy_tv.TvException
import uniffi.commy_tv.TvHost

sealed class Stage {
    data object Starting : Stage()
    data class SignedOut(val problem: String?) : Stage()
    data class ShowingCode(val code: SignInCode) : Stage()
    data class Opening(val words: String) : Stage()
    data object Ready : Stage()
}

class TvModel(
    private val context: Context,
    val server: String = BuildConfig.ACCOUNT_SERVER,
    val store: SecretStore = Keychain(context),
    private val makeCore: (TvHost, String) -> TvClient = { host, origin -> TvClient.named(host, origin, null, DEVICE) },
) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    var stage by mutableStateOf<Stage>(Stage.Starting)
        internal set
    var servers by mutableStateOf<List<ServerRow>>(emptyList())
        internal set
    var openServer by mutableStateOf<ServerInfo?>(null)
        internal set
    var openChannel by mutableStateOf<ChannelInfo?>(null)
        internal set
    var messages by mutableStateOf<List<MessageInfo>>(emptyList())
        internal set
    var listening by mutableStateOf<ChannelInfo?>(null)
        internal set
    var screenOnly by mutableStateOf(false)
        internal set
    var voiceProblem by mutableStateOf<String?>(null)
    var watching by mutableStateOf<Watch?>(null)
        internal set
    var frame by mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null)
        internal set
    var watchProblem by mutableStateOf<String?>(null)
        internal set
    var me by mutableStateOf<String?>(null)
        internal set
    var myName by mutableStateOf<String?>(null)
        internal set
    var live by mutableStateOf<List<LiveItem>>(emptyList())
        internal set
    var room by mutableStateOf<String?>(null)
    var showingPeople by mutableStateOf(false)
    var dmWanted by mutableStateOf<DmThread?>(null)
    var dmThreads by mutableStateOf<List<DmThread>>(emptyList())
        internal set
    var openDm by mutableStateOf<DmThread?>(null)
        internal set
    var dmMessages by mutableStateOf<List<MessageInfo>>(emptyList())
        internal set
    var mic by mutableStateOf<String?>(null)
        internal set
    var muted by mutableStateOf(true)
        internal set
    var micProblem by mutableStateOf<String?>(null)
    var hushed by mutableStateOf(false)
        internal set
    var blocked by mutableStateOf<Set<String>>(emptySet())
        internal set
    var safety by mutableStateOf<SafetyStep?>(null)
        internal set
    var phoneTalkHelp by mutableStateOf(false)
    private var atHome = true
    var pendingChannel: String? = null

    val speakers = Speakers(context)
    val sounds = Sounds(context)
    val faces = Faces(scope)
    val expressions = Expressions(scope)
    val linked = LinkedPictures(scope)
    val theater = Theater(context, scope)
    val plex = PlexLibrary(context, scope)
    var askMicPermission: suspend () -> Boolean = { false }

    private val web = Web(server)
    private lateinit var host: CoreHost
    private lateinit var core: TvClient
    private var signIn: Job? = null
    private var keepActive: Job? = null
    private var keepWithCompany: Job? = null
    private var roomBeforeAfk: Pair<ChannelInfo, String>? = null
    private var lastActivity = 0L
    private var liveSoon: Job? = null
    private val frames = FrameDecoder { feed, user, image -> scope.launch { show(feed, user, image) } }

    init {
        startCore()
        theater.model = this
        plex.model = this
        faces.ask = ::send
        expressions.ask = ::send
    }

    val listeningNow: ChannelInfo?
        get() {
            val current = listening ?: return null
            return openServer?.channels?.firstOrNull { it.id == current.id } ?: current
        }

    val myVoiceRoom: String?
        get() {
            val mine = me ?: return null
            return openServer?.members?.firstOrNull { it.id == mine }?.voiceChannel
        }

    fun voiceElsewhere(channel: ChannelInfo): Boolean = myVoiceRoom == channel.id && (screenOnly || listening?.id != channel.id)

    val hasMic: Boolean get() = speakers.micShowing

    suspend fun start() {
        if (store.read(CoreHost.SESSION_TOKEN_KEY) == null) stage = Stage.SignedOut(null) else open()
    }

    fun beginSignIn() {
        signIn?.cancel()
        val flow = DeviceSignIn(server, web)
        signIn = scope.launch {
            try {
                val token = flow.run { code -> stage = Stage.ShowingCode(code) }
                store.write(CoreHost.SESSION_TOKEN_KEY, token)
                open()
            } catch (stop: CancellationException) {
                stage = Stage.SignedOut(null)
                throw stop
            } catch (problem: SignInProblem.Refused) {
                stage = Stage.SignedOut(problem.words)
            } catch (_: Exception) {
                stage = Stage.SignedOut("Could not reach ${web.address("/")?.host ?: "the account server"}.")
            }
        }
    }

    fun cancelSignIn() {
        signIn?.cancel()
        stage = Stage.SignedOut(null)
    }

    private fun startCore() {
        host = CoreHost(web, store, speakers) { event, payload ->
            val feed = Feed.of(event)
            if (feed != null) frames.offer(feed, payload) else scope.launch { heard(event, payload) }
        }
        core = makeCore(host, server)
    }

    suspend fun signOut() {
        signIn?.cancel()
        watching?.let { stopWatching(it) }
        val id = openServer?.id
        if (listening != null && id != null) {
            runCatching { send(if (screenOnly) "set_screen_room" else "set_voice_channel", mapOf("serverId" to id)) }
            listening = null
        }
        closeServer()
        runCatching { core.invoke("account_sign_out", "{}") }
        store.remove(CoreHost.SESSION_TOKEN_KEY)
        host.stopVoice()
        keepActive?.cancel()
        keepWithCompany?.cancel()
        roomBeforeAfk = null
        liveSoon?.cancel()
        plex.forget()
        faces.forget()
        servers = emptyList()
        dmThreads = emptyList()
        openDm = null
        dmMessages = emptyList()
        live = emptyList()
        me = null
        myName = null
        hushed = false
        watchProblem = null
        micProblem = null
        pendingChannel = null
        core.close()
        startCore()
        stage = Stage.SignedOut(null)
    }

    fun shutDown() {
        signIn?.cancel()
        keepActive?.cancel()
        keepWithCompany?.cancel()
        liveSoon?.cancel()
        theater.shutDown()
        host.stopVoice()
        core.close()
        scope.cancel()
    }

    suspend fun send(cmd: String, args: Map<String, Any?>): String = core.invoke(cmd, Json.encode(args))

    private suspend fun ask(cmd: String): Json? = Json.parse(core.invoke(cmd, "{}"))

    val hearsRoom: Boolean get() = listening != null && !screenOnly && !hushed

    suspend fun toggleHearingRoom() {
        val channel = listening
        if (screenOnly && channel != null) {
            hush(false)
            takeVoice(channel)
        } else {
            hush(!hushed)
        }
    }

    private fun hush(on: Boolean) {
        hushed = on
        speakers.hush(on)
    }

    suspend fun listen(channel: ChannelInfo) {
        voiceProblem = null
        if (voiceElsewhere(channel)) beScreen(channel) else takeVoice(channel)
    }

    private suspend fun takeVoice(channel: ChannelInfo): Boolean {
        val current = openServer ?: return false
        try {
            send("set_muted", mapOf("muted" to (mic == null || muted)))
            send("set_voice_channel", mapOf("serverId" to current.id, "channelId" to channel.id))
            Log.i(SEAT_LOG, "took the voice seat in ${channel.id}")
            screenOnly = false
            listening = channel
            noteActivity()
            keepActiveWithCompany()
            refreshServer()
            return true
        } catch (problem: Exception) {
            Log.w(SEAT_LOG, "could not take the voice seat in ${channel.id}: $problem")
            voiceProblem = refusal(problem) ?: "Could not join ${channel.name}."
        }
        return false
    }

    private suspend fun beScreen(channel: ChannelInfo): Boolean {
        val current = openServer ?: return false
        try {
            send("set_screen_room", mapOf("serverId" to current.id, "channelId" to channel.id))
            Log.i(SEAT_LOG, "became the screen in ${channel.id}")
        } catch (problem: Exception) {
            Log.w(SEAT_LOG, "could not become the screen in ${channel.id}: $problem")
            voiceProblem = refusal(problem) ?: "Could not use this TV as the screen."
            return false
        }
        dropMic()
        screenOnly = true
        listening = channel
        phoneTalkHelp = false
        refreshServer()
        return true
    }

    private suspend fun handedOver() {
        Log.i(SEAT_LOG, "another device of this account took the voice seat")
        dropMic()
        val keepsRun = theater.holdForHandOver()
        repeat(SCREEN_TRIES) { attempt ->
            if (attempt > 0) delay(SCREEN_RETRY_MS)
            refreshServer()
            val roomId = myVoiceRoom
            val channel = openServer?.channels?.firstOrNull { it.id == roomId }
            if (channel != null && beScreen(channel)) {
                voiceProblem = null
                if (keepsRun) theater.keepAfterHandOver()
                return
            }
        }
        screenOnly = false
        listening = null
        theater.reconcile(null)
        voiceProblem = "You joined voice on another device."
    }

    private suspend fun screenEnded(payload: String) {
        val ended = Json.parse(payload)
        val current = openServer ?: return
        if (!screenOnly || ended?.get("server")?.text != current.id || ended["channel"]?.text != listening?.id) return
        val why = ended["why"]?.text ?: ""
        Log.i(SEAT_LOG, "screen ended: $why")
        if (why == "left" && stayAfterPhoneLeft()) return
        screenOnly = false
        if (why == "moved") {
            val to = ended["room"]?.text
            val channel = current.channels.firstOrNull { it.id == to }
            if (channel != null && beScreen(channel)) {
                theater.reconcile(listeningNow)
                return
            }
        }
        listening = null
        theater.reconcile(null)
        voiceProblem = if (why == "taken") "The picture moved back to your phone or computer." else "Your phone or computer left this room. Press Listen on this TV to stay."
    }

    private suspend fun stayAfterPhoneLeft(): Boolean {
        val channel = listening ?: return false
        val keepsRun = theater.holdForHandOver()
        if (!takeVoice(channel)) return false
        voiceProblem = null
        if (keepsRun) theater.keepAfterHandOver()
        return true
    }

    suspend fun watch(watch: Watch, channel: ChannelInfo) {
        val current = openServer ?: return
        if (listening?.id != channel.id) listen(channel)
        frame = null
        watchProblem = null
        watching = watch
        keepActiveWhileWatching()
        try {
            send(watch.feed.watchCommand, mapOf("serverId" to current.id, "userId" to watch.user))
        } catch (problem: Exception) {
            if (watching == watch) watchProblem = refusal(problem) ?: "Could not open ${watch.name}'s stream."
        }
    }

    suspend fun stopWatching(watch: Watch) {
        if (watching == watch) {
            watching = null
            frame = null
            watchProblem = null
        }
        runCatching { send(watch.feed.stopCommand, mapOf("userId" to watch.user)) }
    }

    suspend fun wantMic() {
        micProblem = null
        if (!hasMic) {
            phoneTalkHelp = true
            return
        }
        if (!askMicPermission()) {
            micProblem = "Commy isn't allowed to use the microphone. Allow it in this TV's settings under Apps."
            return
        }
        if (!startMic()) micProblem = "This TV's microphone could not be started."
    }

    private suspend fun startMic(): Boolean {
        val on = speakers.startMic { pcm -> core.voiceFrame(pcm.toList()) }
        speakers.micLost = { scope.launch { micWentAway() } }
        if (!on || listening == null || screenOnly) {
            if (on) speakers.stopMic()
            return false
        }
        mic = speakers.micName ?: "Microphone"
        micProblem = null
        setMuted(false)
        return true
    }

    private suspend fun micWentAway() {
        if (mic == null) return
        mic = null
        micProblem = "The microphone disconnected. Your mic is off."
        setMuted(true)
    }

    private fun dropMic() {
        micProblem = null
        if (mic == null) return
        speakers.stopMic()
        mic = null
        muted = true
    }

    suspend fun setMuted(now: Boolean) {
        muted = now || mic == null
        noteActivity()
        runCatching { send("set_muted", mapOf("muted" to muted)) }
    }

    fun noteActivity() {
        if (listening == null || System.currentTimeMillis() - lastActivity <= 30_000) return
        lastActivity = System.currentTimeMillis()
        scope.launch { runCatching { send("note_user_activity", emptyMap()) } }
    }

    private fun keepActiveWhileWatching() {
        keepActive?.cancel()
        keepActive = scope.launch {
            while (isActive && watching != null) {
                noteActivity()
                delay(60_000)
            }
        }
    }

    val hasCompany: Boolean
        get() {
            val here = listeningNow ?: return false
            val mine = me ?: return false
            return here.voiceUserIds.any { it != mine }
        }

    private fun keepActiveWithCompany() {
        keepWithCompany?.cancel()
        keepWithCompany = scope.launch {
            while (isActive && listening != null && !screenOnly) {
                if (hasCompany) noteActivity()
                delay(60_000)
            }
        }
    }

    suspend fun backFromAfk() {
        val (left, afk) = roomBeforeAfk ?: return
        roomBeforeAfk = null
        if (listening?.id != afk) return
        val room = openServer?.channels?.firstOrNull { it.id == left.id } ?: return
        voiceProblem = null
        listen(room)
    }

    private fun movedAway(payload: String) {
        val moved = Json.parse(payload)
        val current = openServer ?: return
        val to = moved?.get("channel")?.text ?: return
        if (moved["server"]?.text != current.id) return
        roomBeforeAfk = listening?.let { it to to }
        listening = current.channels.firstOrNull { it.id == to }
        theater.reconcile(listeningNow)
        val name = moved["name"]?.text ?: "the AFK room"
        voiceProblem = "Moved to $name because nothing was pressed for a while."
        scope.launch { refreshServer() }
    }

    private fun show(feed: Feed, user: String, image: androidx.compose.ui.graphics.ImageBitmap) {
        val current = watching ?: return
        if (current.feed == feed && current.user == user) frame = image
    }

    suspend fun stopListening() {
        val current = openServer ?: return
        if (listening == null) return
        val screen = screenOnly
        screenOnly = false
        listening = null
        theater.reconcile(null)
        dropMic()
        runCatching { send(if (screen) "set_screen_room" else "set_voice_channel", mapOf("serverId" to current.id)) }
    }

    suspend fun arrive(id: String) {
        atHome = false
        if (openServer?.id != id) {
            if (listening != null) stopListening()
            openServer = null
            open(server = id)
            return
        }
        val wanted = openServer?.channels?.firstOrNull { it.id == pendingChannel }
        pendingChannel = null
        if (wanted != null && wanted.isVoice) room = wanted.id
        else if (wanted != null && wanted.holdsMessages) open(channel = wanted)
    }

    fun leaveServer() {
        if (listening == null) {
            closeServer()
            return
        }
        atHome = true
        room = null
        refreshLiveSoon()
    }

    suspend fun open(server: String) {
        openChannel = null
        messages = emptyList()
        room = null
        openServer = runCatching { ServerInfo.parse(send("get_server", mapOf("serverId" to server))) }.getOrNull()
        openServer?.members?.let(faces::learn)
        val wanted = openServer?.channels?.firstOrNull { it.id == pendingChannel }
        pendingChannel = null
        val first = openServer?.groups?.flatMap { it.channels }?.firstOrNull { it.holdsMessages }
        if (wanted != null && wanted.holdsMessages) open(channel = wanted)
        else if (first != null) open(channel = first)
        if (wanted != null && wanted.isVoice) room = wanted.id
    }

    suspend fun say(words: String): String? {
        val text = words.trim()
        val current = openServer ?: return null
        val channel = openChannel ?: return null
        if (text.isEmpty()) return null
        noteActivity()
        return try {
            send("send_message", mapOf("serverId" to current.id, "channelId" to channel.id, "content" to text))
            refreshMessages()
            null
        } catch (problem: Exception) {
            refusal(problem) ?: "That message could not be sent."
        }
    }

    suspend fun refreshDms() {
        if (stage != Stage.Ready) return
        runCatching { DmThread.list(send("list_dm_threads", emptyMap())) }.getOrNull()?.let { found ->
            dmThreads = found.filter { it.kind == "inbox" && !it.blocked }
        }
        refreshDmMessages()
    }

    suspend fun message(user: String) {
        val thread = runCatching { DmThread.from(Json.parse(send("open_dm", mapOf("userId" to user))) ?: Json.Null) }.getOrNull() ?: return
        dmWanted = thread
    }

    fun askAbout(target: ReportTarget) {
        safety = SafetyStep.Menu(target)
    }

    fun step(next: SafetyStep) {
        safety = null
        scope.launch {
            delay(350)
            safety = next
        }
    }

    fun dropSafety() {
        safety = null
    }

    suspend fun loadSafety() {
        runCatching { SafetyView.blocked(send("get_safety", emptyMap())) }.getOrNull()?.let { blocked = it }
    }

    suspend fun setBlocked(target: ReportTarget, on: Boolean) {
        try {
            send("set_blocked", mapOf("userId" to target.user, "blocked" to on))
            loadSafety()
            refreshDms()
            if (on && (openDm?.user == target.user || dmWanted?.user == target.user)) dmWanted = null
            step(SafetyStep.Done(target, if (on) "Blocked ${target.name}" else "Unblocked ${target.name}", false))
        } catch (problem: Exception) {
            val words = refusal(problem)
                ?: if (on) "${target.name} could not be blocked. Try again." else "${target.name} could not be unblocked. Try again."
            step(SafetyStep.Done(target, words, false))
        }
    }

    private suspend fun sharedServer(user: String): String? {
        openServer?.let { current -> if (current.members.any { it.id == user }) return current.id }
        for (row in servers) {
            val info = runCatching { ServerInfo.parse(send("get_server", mapOf("serverId" to row.id))) }.getOrNull() ?: continue
            if (info.members.any { it.id == user }) return row.id
        }
        return null
    }

    suspend fun report(target: ReportTarget, reason: ReportReason) {
        val serverId = target.serverId ?: sharedServer(target.user)
        if (serverId == null) {
            step(SafetyStep.Done(target, "You can report ${target.name} once you share a server. You can still block them.", true))
            return
        }
        val args = mutableMapOf<String, Any?>("serverId" to serverId, "userId" to target.user, "reason" to reason.wire, "note" to "")
        if (target.messageId != null && target.channelId != null) {
            args["channelId"] = target.channelId
            args["messageIds"] = listOf(target.messageId)
        }
        try {
            step(SafetyStep.Done(target, ReportSent.words(send("report_user", args)), true))
        } catch (problem: Exception) {
            step(SafetyStep.Done(target, refusal(problem) ?: "The report was not sent. Try again.", false))
        }
    }

    suspend fun openDm(thread: DmThread) {
        openDm = thread
        dmMessages = emptyList()
        refreshDmMessages()
    }

    fun closeDm(thread: DmThread) {
        if (openDm != thread) return
        openDm = null
        dmMessages = emptyList()
    }

    private suspend fun refreshDmMessages() {
        val thread = openDm ?: return
        val found = runCatching { DmMessages.shown(send("get_dm_messages", mapOf("userId" to thread.user)), myName) }.getOrNull() ?: return
        if (openDm?.user == thread.user) dmMessages = found
    }

    suspend fun say(words: String, thread: DmThread): String? {
        val text = words.trim()
        if (text.isEmpty()) return null
        return try {
            send("send_dm", mapOf("userId" to thread.user, "content" to text))
            refreshDms()
            null
        } catch (problem: Exception) {
            refusal(problem) ?: "That message could not be sent."
        }
    }

    suspend fun refreshLive() {
        if (stage != Stage.Ready || !atHome) return
        val found = mutableListOf<LiveItem>()
        for (row in servers.take(12)) {
            val info = runCatching { ServerInfo.parse(send("get_server", mapOf("serverId" to row.id))) }.getOrNull() ?: continue
            found += info.live(row)
            faces.learn(info.members)
        }
        live = found.sortedBy { it.rank }
        refreshDms()
    }

    private fun refreshLiveSoon() {
        liveSoon?.cancel()
        liveSoon = scope.launch {
            delay(1_000)
            refreshLive()
        }
    }

    suspend fun open(channel: ChannelInfo) {
        noteActivity()
        showingPeople = false
        openChannel = channel
        messages = emptyList()
        refreshMessages()
    }

    fun closeServer() {
        val id = openServer?.id
        if (listening != null && id != null) {
            val leave = if (screenOnly) "set_screen_room" else "set_voice_channel"
            scope.launch { runCatching { send(leave, mapOf("serverId" to id)) } }
        }
        screenOnly = false
        listening = null
        theater.reconcile(null)
        dropMic()
        voiceProblem = null
        room = null
        atHome = true
        openServer = null
        openChannel = null
        showingPeople = false
        dmWanted = null
        messages = emptyList()
        refreshLiveSoon()
    }

    suspend fun refreshServer() {
        val id = openServer?.id ?: return
        val fresh = runCatching { ServerInfo.parse(send("get_server", mapOf("serverId" to id))) }.getOrNull() ?: return
        if (openServer?.id != id) return
        noteRoomPeople(openServer, fresh)
        openServer = fresh
        faces.learn(fresh.members)
        openChannel?.let { channel -> fresh.channels.firstOrNull { it.id == channel.id }?.let { openChannel = it } }
        theater.reconcile(listeningNow)
    }

    private fun noteRoomPeople(before: ServerInfo?, after: ServerInfo) {
        val room = listening?.id ?: return
        val was = before?.channels?.firstOrNull { it.id == room }?.voiceUserIds
        val now = after.channels.firstOrNull { it.id == room }?.voiceUserIds
        if (was != now) Log.i(SEAT_LOG, "in $room now: ${now?.joinToString() ?: "nobody"}")
    }

    private suspend fun refreshMessages() {
        val current = openServer ?: return
        val channel = openChannel ?: return
        if (!channel.holdsMessages) return
        val found = runCatching { MessageInfo.list(send("get_messages", mapOf("serverId" to current.id, "channelId" to channel.id))) }.getOrNull() ?: return
        if (openChannel?.id == channel.id) messages = found
    }

    private suspend fun open() {
        stage = Stage.Opening("Signing in")
        try {
            val status = ask("account_status")
            if (status?.get("signed_in")?.flag != true) {
                store.remove(CoreHost.SESSION_TOKEN_KEY)
                stage = Stage.SignedOut("Your sign-in ended. Sign in again.")
                return
            }
            stage = Stage.Opening("Opening your servers")
            follow(ask("web_unlock"))
        } catch (problem: Exception) {
            stage = Stage.SignedOut(refusal(problem) ?: problem.toString())
        }
    }

    private fun follow(unlock: Json?) {
        when (unlock?.get("state")?.text) {
            "unlocked" -> {
                stage = Stage.Ready
                scope.launch {
                    refreshServers()
                    learnMe()
                    loadSafety()
                    refreshDms()
                }
            }
            "asking" -> stage = Stage.Opening("Approve this Google TV on your phone or computer")
            "signed_out" -> stage = Stage.SignedOut(unlock["detail"]?.text)
            else -> stage = Stage.Opening(unlock?.get("detail")?.text?.takeIf { it.isNotEmpty() } ?: "Opening your servers")
        }
    }

    private suspend fun learnMe() {
        if (me != null) return
        val user = runCatching { ask("get_user") }.getOrNull() ?: return
        me = user["id"]?.text
        myName = user["display_name"]?.text ?: user["username"]?.text
        me?.let { faces.learn(it, user["avatar"]?.text, user["node"]?.text) }
    }

    private suspend fun refreshServers() {
        val reply = runCatching { core.invoke("list_servers", "{}") }.getOrNull() ?: return
        servers = ServerRow.list(reply)
        refreshLiveSoon()
    }

    private fun heard(event: String, payload: String) {
        when (event) {
            "web-unlock-changed" -> follow(Json.parse(payload))
            "servers-changed", "web-servers-loaded" -> if (stage == Stage.Ready) scope.launch { refreshServers() }
            "server-event" -> if (stage == Stage.Ready) scope.launch {
                refreshServers()
                refreshServer()
            }
            "message-created" -> scope.launch { refreshMessages() }
            "safety-changed" -> scope.launch { loadSafety() }
            "dm-changed", "dm-received", "dm-sending" -> scope.launch { refreshDms() }
            "afk-moved" -> movedAway(payload)
            "activity-input" -> theater.hear(payload)
            "voice-speaking" -> theater.heardSpeaking(payload)
            "plex-link-changed" -> {
                theater.plexLinked()
                plex.linkChanged(payload == "true")
            }
            "voice-elsewhere" -> scope.launch { handedOver() }
            "screen-ended" -> scope.launch { screenEnded(payload) }
        }
    }

    companion object {
        const val DEVICE = "Google TV"
        private const val SEAT_LOG = "commy.seat"

        private const val SCREEN_TRIES = 4
        private const val SCREEN_RETRY_MS = 1_000L
        fun refusal(problem: Throwable): String? = (problem as? TvException.Refused)?.reason
    }
}
