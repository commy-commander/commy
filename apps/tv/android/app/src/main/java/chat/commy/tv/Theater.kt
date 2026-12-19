package chat.commy.tv

import android.content.Context
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.net.URI
import java.util.UUID
import kotlin.math.max
import kotlin.math.min

class Theater(private val context: Context, private val scope: CoroutineScope) {
    sealed class Stage {
        data object Idle : Stage()
        data object Loading : Stage()
        data object Ready : Stage()
        data class Problem(val words: String, val detail: String? = null, val lowerHelps: Boolean = false) : Stage()
        data class Youtube(val video: String) : Stage()
        data object PlexSignIn : Stage()
    }

    data class Track(val id: Long, val label: String, val picked: Boolean)
    data class Watcher(val id: String, val name: String)
    data class Quality(val name: String, val kbps: Int?, val height: Int?)

    private data class PlexPlay(val server: String, val item: String, val session: String?)

    var open by mutableStateOf(false)
    var room by mutableStateOf<WatchRoom?>(null)
        internal set
    var stage by mutableStateOf<Stage>(Stage.Idle)
        internal set
    var time by mutableStateOf(0.0)
        internal set
    var length by mutableStateOf<Double?>(null)
        internal set
    val talking = mutableStateListOf<String>()
    var audio by mutableStateOf<List<Track>>(emptyList())
        internal set
    var subtitles by mutableStateOf<List<Track>>(emptyList())
        internal set
    var pinned by mutableStateOf(false)
        internal set

    private val prefs = context.getSharedPreferences("chat.commy.tv.settings", Context.MODE_PRIVATE)
    var quality by mutableStateOf(prefs.getString(QUALITY_KEY, "Original") ?: "Original")
        internal set

    lateinit var model: TvModel
    var player by mutableStateOf<ExoPlayer?>(null)
        internal set

    private var seq = System.currentTimeMillis().toDouble()
    private var channel: String? = null
    private var loaded: String? = null
    private var loading = 0
    private var plexTries = 0
    private var ticker: Job? = null
    private var closing: Job? = null
    private var holding: Job? = null
    private var arrivedAt = 0L
    private var runWire: Pair<Json?, Json?>? = null
    private var plexStop: Job? = null
    private var endedRun: String? = null
    private var advancedFrom: String? = null
    private var startAt: Pair<String, Double>? = null
    private var seeking = false
    private var plex: PlexPlay? = null
    private var plexItem: Pair<String, String>? = null
    private var plexReportedAt = 0L
    private val picks = mutableMapOf<String, Long>()
    private val started = mutableSetOf<String>()
    private var synced = true
    private var syncWait: Job? = null
    private var failure: PlaybackException? = null
    private var ended = false

    private val nowMs: Double get() = System.currentTimeMillis().toDouble()
    private val clock = SharedClock()
    private val sharedMs: Double get() = clock.now(nowMs)

    val playsPlex: Boolean get() = room?.run?.source is WatchSource.Plex

    private val choice: Map<String, Any?>
        get() {
            val out = picks.toMutableMap<String, Any?>()
            qualities.firstOrNull { it.name == quality }?.let { level ->
                level.kbps?.let { out["maxKbps"] = it }
                level.height?.let { out["maxHeight"] = it }
            }
            return out
        }

    fun tryLowerQuality() = pickQuality(PlaybackWords.LOWER_QUALITY)

    fun pickQuality(name: String) {
        if (name == quality) return
        quality = name
        prefs.edit().putString(QUALITY_KEY, name).apply()
        if (playsPlex) reload()
    }

    private fun names(): Map<String, String> {
        val here = model.listeningNow ?: return emptyMap()
        val names = LinkedHashMap<String, String>()
        here.voiceUserIds.zip(here.voiceUsers).forEach { (id, name) -> names.putIfAbsent(id, name) }
        return names
    }

    val watchers: List<Watcher>
        get() {
            val room = room ?: return emptyList()
            val names = names()
            return room.participants.mapNotNull { id -> names[id]?.let { Watcher(id, it) } }
        }

    val talkingName: String?
        get() {
            val names = names()
            return talking.firstNotNullOfOrNull { names[it] }
        }

    val canControl: Boolean
        get() {
            val room = room ?: return false
            if (stage != Stage.Ready || !synced) return false
            return room.watches(model.me)
        }

    private val keeps: Boolean get() = mine && synced

    val canSkip: Boolean get() = room?.maySkip(model.me) ?: false

    val mine: Boolean
        get() {
            val room = room ?: return false
            val me = model.me ?: return false
            return room.run.starter == me
        }

    val takesPlex: Boolean get() = room?.let { !it.run.listen } ?: true

    fun nameOf(user: String): String = model.openServer?.nameOf(user) ?: "Someone"

    fun reconcile(here: ChannelInfo?) {
        pinned = here?.activityChannel != null
        if (here != null && here.id != channel) arrivedAt = System.currentTimeMillis()
        val next = here?.let { WatchRun.of(it.activity, it.mediaWatch) }
        if (here != null && next != null) runWire = here.activity to here.mediaWatch
        if (here != null && next == null && holdsForHandOver(here.id)) return
        if (here == null || next == null) {
            channel = here?.id
            if (here == null) talking.clear()
            if (room != null) endRun()
            return
        }
        val arriving = channel != here.id || System.currentTimeMillis() - arrivedAt < ARRIVAL_WINDOW_MS
        channel = here.id
        val current = room
        if (current != null && current.run.id == next.id) {
            if (current.run.starter != next.starter) takeOver(current, next)
            return
        }
        adopt(next, arriving)
    }

    private fun takeOver(current: WatchRoom, next: WatchRun) {
        Log.i(LOG, "run ${next.id} now kept by ${nameOf(next.starter)}")
        val handed = current.handedTo(next)
        room = handed
        if (!keeps) return
        sendInput(handed.syncWire(sharedMs))
        if (handed.queue.isNotEmpty()) sendLineup()
    }

    private fun holdsForHandOver(here: String): Boolean {
        if (holding != null) return true
        if (channel != here || !model.screenOnly) return false
        return holdForHandOver()
    }

    fun holdForHandOver(): Boolean {
        val current = room ?: return false
        if (!mine) return false
        if (holding != null) return true
        Log.i(LOG, "holding run ${current.run.id} while the seat moves")
        holding = scope.launch {
            delay((HAND_OVER_WAIT * 1000).toLong())
            holding = null
            if (room?.run?.id == current.run.id) endRun()
        }
        return true
    }

    suspend fun keepAfterHandOver() {
        val current = room ?: return
        val server = model.openServer?.id ?: return
        val (activity, media) = runWire ?: return
        val again = if (media != null) "set_media_watch" to mapOf("serverId" to server, "watch" to media.plain)
        else if (activity != null) "set_activity" to mapOf("serverId" to server, "activity" to activity.plain)
        else return
        try {
            model.send(again.first, again.second)
        } catch (problem: Exception) {
            Log.e(LOG, "could not keep run ${current.run.id}: $problem")
            return
        }
        holding?.cancel()
        holding = null
        Log.i(LOG, "kept run ${current.run.id} after the seat moved")
        model.refreshServer()
        val kept = room ?: return
        if (kept.run.id != current.run.id) return
        sendInput(kept.syncWire(sharedMs))
        sendLineup()
    }

    private fun adopt(next: WatchRun, arriving: Boolean) {
        closing?.cancel()
        holding?.cancel()
        holding = null
        Log.i(LOG, "run ${next.id} begins, open $open")
        val current = room
        if (current != null && current.continues(next)) {
            room = current.carried(next)
        } else {
            room = WatchRoom(next)
            syncWait?.cancel()
            synced = started.contains(next.id)
        }
        picks.clear()
        releaseMedia()
        if (open || arriving || model.screenOnly) {
            open = true
            begin()
        }
    }

    private fun changeRoom(change: (WatchRoom) -> Unit) {
        val copy = room?.copy() ?: return
        change(copy)
        room = copy
    }

    private fun askForSync(run: String) {
        syncWait?.cancel()
        syncWait = scope.launch {
            repeat(SYNC_ASKS) {
                if (room?.run?.id != run || synced) return@launch
                sendInput("join")
                delay((SYNC_WAITS * 1000 / SYNC_ASKS).toLong())
            }
            if (room?.run?.id != run) return@launch
            synced = true
            sync()
        }
    }

    private fun endRun() {
        holding?.cancel()
        holding = null
        room?.let {
            Log.i(LOG, "run ${it.run.id} ended")
            started.remove(it.run.id)
        }
        room = null
        releaseMedia()
        if (!open) return
        closing?.cancel()
        closing = scope.launch {
            delay((BETWEEN_VIDEOS * 1000).toLong())
            if (room == null) open = false
        }
    }

    fun enter() {
        if (room == null) return
        open = true
        begin()
    }

    fun close() {
        closing?.cancel()
        ticker?.cancel()
        ticker = null
        open = false
        releaseMedia()
        val room = room ?: return
        val me = model.me ?: return
        if (me != room.run.starter && room.watches(me)) {
            changeRoom { it.participants = it.participants.filter { id -> id != me } }
            sendInput("leave")
        }
    }

    private fun begin() {
        val room = room ?: return
        val me = model.me ?: return
        val joins = !room.watches(me)
        if (joins) changeRoom { it.participants = it.participants + me }
        if (!synced) askForSync(room.run.id) else if (joins) sendInput("join")
        load()
        if (ticker == null) {
            ticker = scope.launch {
                launch { keepClock() }
                while (isActive) {
                    tick()
                    delay(500)
                }
            }
        }
    }

    private suspend fun keepClock() {
        while (true) {
            runCatching { model.send("server_clock", emptyMap()) }.getOrNull()?.let { clock.heard(Json.parse(it)) }
            delay(SharedClock.REFRESH_MS)
        }
    }

    private fun load() {
        val room = room ?: return
        if (loaded == room.run.id) return
        loaded = room.run.id
        loading += 1
        when (val source = room.run.source) {
            is WatchSource.Youtube -> stage = Stage.Youtube(source.video)
            is WatchSource.File -> stage = Stage.Problem("This was shared as a file. Google TV can't play shared files yet.")
            is WatchSource.Link -> {
                val address = secureAddress(source.url)
                if (address == null) {
                    stage = Stage.Problem(CANT_PLAY)
                    return
                }
                stage = Stage.Loading
                start(address)
            }
            is WatchSource.Plex -> {
                stage = Stage.Loading
                val turn = loading
                scope.launch { loadPlex(source.library, source.item, turn) }
            }
        }
    }

    private suspend fun loadPlex(server: String, item: String, turn: Int) {
        plexStop?.join()
        val signedIn = runCatching { model.send("plex_status", emptyMap()) }.getOrNull() == "true"
        if (turn != loading) return
        if (!signedIn) {
            stage = Stage.PlexSignIn
            return
        }
        try {
            val stream = Json.parse(model.send("plex_play", mapOf("server" to server, "item" to item, "choice" to choice)))
            val session = stream?.get("session")?.text
            if (turn != loading) {
                if (session != null) runCatching { model.send("plex_stop", mapOf("server" to server, "session" to session)) }
                return
            }
            val path = stream?.get("path")?.text
            if (path == null) {
                stage = Stage.Problem(PlaybackWords.PLEX_FAILED)
                return
            }
            plex = PlexPlay(server, item, session)
            plexItem = server to item
            audio = tracks(stream["audio"])
            subtitles = tracks(stream["subtitles"])
            start(path)
        } catch (problem: Exception) {
            if (turn == loading && !retryPlex(server, item)) {
                stage = Stage.Problem(TvModel.refusal(problem) ?: PlaybackWords.PLEX_FAILED)
            }
        }
    }

    private fun tracks(json: Json?): List<Track> = json?.items?.mapNotNull { track ->
        val id = track["id"]?.number?.toLong() ?: return@mapNotNull null
        Track(id, track["label"]?.text ?: "", track["picked"]?.flag ?: false)
    } ?: emptyList()

    private fun retryPlex(server: String, item: String): Boolean {
        if (plexTries >= PLEX_RETRIES) return false
        plexTries += 1
        Log.i(LOG, "Plex refused, trying again ($plexTries)")
        stage = Stage.Loading
        val turn = loading
        scope.launch {
            delay((PLEX_RETRY_WAIT * 1000).toLong())
            if (turn == loading) loadPlex(server, item, turn)
        }
        return true
    }

    private val listener = object : Player.Listener {
        override fun onPlayerError(error: PlaybackException) {
            failure = error
        }

        override fun onPlaybackStateChanged(state: Int) {
            if (state == Player.STATE_READY) seeking = false
            if (state == Player.STATE_ENDED) {
                ended = true
                finished()
            }
        }
    }

    private fun playerOrMake(): ExoPlayer = player ?: ExoPlayer.Builder(context).build().also {
        it.addListener(listener)
        player = it
    }

    private fun start(address: String) {
        failure = null
        ended = false
        val made = playerOrMake()
        made.setMediaItem(MediaItem.fromUri(address))
        made.prepare()
    }

    private fun releaseMedia() {
        loading += 1
        plexTries = 0
        plexItem = null
        loaded = null
        seeking = false
        failure = null
        val playing = plex
        if (playing != null) {
            val position = (time * 1000).toLong()
            plexStop = scope.launch {
                val report = mutableMapOf<String, Any?>("server" to playing.server, "item" to playing.item, "state" to "stopped", "positionMs" to position)
                playing.session?.let { report["session"] = it }
                runCatching { model.send("plex_report", report) }
                playing.session?.let { runCatching { model.send("plex_stop", mapOf("server" to playing.server, "session" to it)) } }
            }
        }
        plex = null
        player?.let {
            it.stop()
            it.clearMediaItems()
        }
        time = 0.0
        length = null
        audio = emptyList()
        subtitles = emptyList()
        stage = Stage.Idle
    }

    fun shutDown() {
        releaseMedia()
        player?.release()
        player = null
    }

    private fun tick() {
        val made = player ?: return
        if (!open) return
        val failed = failure
        if (failed != null) {
            if (stage != Stage.Loading && stage != Stage.Ready) return
            val retrying = plexItem
            if (retrying != null && plex != null) {
                plex = null
                made.stop()
                made.clearMediaItems()
                failure = null
                if (retryPlex(retrying.first, retrying.second)) return
            }
            Log.e(LOG, "the video failed: $failed")
            stage = if (retrying == null) {
                Stage.Problem(words(failed), PlaybackException.getErrorCodeName(failed.errorCode).removePrefix("ERROR_CODE_").let { "Code $it" })
            } else {
                PlaybackWords.plex(failed, quality).let { Stage.Problem(it.words, it.detail, it.lowerHelps) }
            }
            return
        }
        if (made.playbackState != Player.STATE_READY && made.playbackState != Player.STATE_ENDED && stage != Stage.Ready) return
        if (stage == Stage.Loading) {
            stage = Stage.Ready
            plexTries = 0
            opening()
        }
        time = made.currentPosition / 1000.0
        val total = made.duration
        length = if (total > 0) total / 1000.0 else null
        sync()
        reportPlex()
        if (room?.playback?.playing == true) model.noteActivity()
    }

    private fun sync() {
        val room = room ?: return
        val made = player ?: return
        if (stage != Stage.Ready || seeking) return
        val target = room.playback.target(sharedMs)
        val total = length
        if (total != null && target >= total - 0.25) {
            if (made.playWhenReady) made.pause()
            return
        }
        val current = made.currentPosition / 1000.0
        if (Playback.needsSeek(current, target)) {
            seeking = true
            made.seekTo((target * 1000).toLong())
        }
        if (room.playback.playing && !made.playWhenReady) made.play()
        else if (!room.playback.playing && made.playWhenReady) made.pause()
    }

    private fun reportPlex() {
        val playing = plex ?: return
        val made = player ?: return
        if (stage != Stage.Ready || System.currentTimeMillis() - plexReportedAt < PLEX_REPORT_EVERY * 1000) return
        plexReportedAt = System.currentTimeMillis()
        val report = mutableMapOf<String, Any?>(
            "server" to playing.server,
            "item" to playing.item,
            "state" to if (made.playWhenReady) "playing" else "paused",
            "positionMs" to (time * 1000).toLong(),
        )
        playing.session?.let { report["session"] = it }
        scope.launch { runCatching { model.send("plex_report", report) } }
    }

    private fun opening() {
        val room = room ?: return
        val from = startAt ?: return
        if (!mine || from.first != room.run.id || room.playback.at != null || room.playback.playing) return
        startAt = null
        say(Playback(true, from.second, sharedMs))
    }

    private fun finished() {
        val room = room ?: return
        if (endedRun == room.run.id || !room.watches(model.me)) return
        endedRun = room.run.id
        when {
            !keeps -> sendQueue(mapOf("finished" to mapOf("run" to room.run.id)))
            room.queue.isEmpty() -> say(Playback(false, time, sharedMs))
            else -> advance()
        }
    }

    private fun plexWatch(id: String, library: String, item: String, title: String, starter: String): Map<String, Any?> = mapOf(
        "id" to id,
        "media" to mapOf("provider" to "plex", "library" to library, "item" to item, "title" to QueuedWatch.plain(title)),
        "starter" to starter,
        "started_at" to nowMs.toLong(),
    )

    suspend fun playPlex(library: String, item: String, title: String, from: Double): String? {
        model.backFromAfk()
        val me = model.me
        val server = model.openServer?.id
        if (me == null || server == null || model.listening == null) return "Join a voice room first."
        val id = UUID.randomUUID().toString().lowercase()
        started += id
        try {
            model.send("set_media_watch", mapOf("serverId" to server, "watch" to plexWatch(id, library, item, title, me)))
        } catch (problem: Exception) {
            return TvModel.refusal(problem) ?: "That could not be started."
        }
        Log.i(LOG, "started $id from Plex")
        startAt = id to max(0.0, from)
        scope.launch {
            delay(600)
            model.refreshServer()
            if (room?.run?.id == id) enter()
        }
        return null
    }

    fun queuePlex(library: String, item: String, title: String): String? {
        val room = room ?: return "Nothing is playing in this room."
        val me = model.me ?: return "Nothing is playing in this room."
        if (room.run.listen) return "Plex titles can't be added to Listen together yet."
        if (room.queue.size >= QueuedWatch.MOST) return "Up next is full."
        val plain = QueuedWatch.plain(title)
        val change = mapOf(
            "add" to mapOf(
                "source" to QueuedWatch.standIn,
                "title" to plain,
                "media" to mapOf("provider" to "plex", "library" to library, "item" to item, "title" to plain),
            ),
        )
        if (!room.watches(me)) {
            changeRoom { it.participants = it.participants + me }
            sendInput("join")
        }
        if (keeps) keep(Json.of(change), me) else sendQueue(change)
        return null
    }

    fun remove(item: QueuedWatch) {
        val me = model.me ?: return
        if (!mine && item.by != me) return
        val change = mapOf("remove" to mapOf("slot" to item.slot))
        if (keeps) keep(Json.of(change), me) else sendQueue(change)
    }

    fun mayRemove(item: QueuedWatch): Boolean = mine || item.by == model.me

    fun stopForEveryone() {
        val room = room ?: return
        val server = model.openServer?.id ?: return
        if (!mine) return
        scope.launch {
            try {
                if (room.run.source is WatchSource.Plex) {
                    model.send("set_media_watch", mapOf("serverId" to server, "watch" to null))
                } else {
                    model.send("set_activity", mapOf("serverId" to server, "activity" to null))
                }
                model.refreshServer()
            } catch (problem: Exception) {
                Log.e(LOG, "could not stop: $problem")
            }
        }
    }

    private fun keep(change: Json, by: String) {
        if (!keeps) return
        val copy = room?.copy() ?: return
        val kept = copy.keep(change, by)
        room = copy
        Log.i(LOG, "kept ${change.kind} from ${nameOf(by)}: $kept")
        when (kept) {
            WatchRoom.Kept.Lineup -> sendLineup()
            WatchRoom.Kept.Advance -> advance()
            WatchRoom.Kept.Nothing -> Unit
        }
    }

    private fun sendLineup() {
        val room = room ?: return
        if (keeps) sendQueue(room.lineupWire)
    }

    private fun advance() {
        val room = room ?: return
        val me = model.me ?: return
        val server = model.openServer?.id ?: return
        val next = room.queue.firstOrNull() ?: return
        if (!keeps || advancedFrom == room.run.id) return
        advancedFrom = room.run.id
        val id = UUID.randomUUID().toString().lowercase()
        started += id
        scope.launch {
            try {
                val source = next.source
                if (source is WatchSource.Plex) {
                    model.send("set_media_watch", mapOf("serverId" to server, "watch" to plexWatch(id, source.library, source.item, source.title, me)))
                } else {
                    val activity = mutableMapOf<String, Any?>(
                        "id" to id,
                        "kind" to mapOf("watch" to mapOf("source" to next.sourceWire)),
                        "starter" to me,
                        "started_at" to nowMs.toLong(),
                    )
                    if (room.run.listen) activity["more"] = "listen"
                    model.send("set_activity", mapOf("serverId" to server, "activity" to activity))
                }
            } catch (problem: Exception) {
                advancedFrom = null
                Log.e(LOG, "could not play the next one: $problem")
                return@launch
            }
            model.refreshServer()
            val carried = this@Theater.room?.copy() ?: return@launch
            if (carried.run.id != id) return@launch
            val at = sharedMs
            carried.playback = Playback(true, 0.0, at)
            this@Theater.room = carried
            sendInput(carried.syncWire(at))
            sendLineup()
            sync()
        }
    }

    private fun currentSeconds(): Double = player?.currentPosition?.let { it / 1000.0 } ?: time

    fun togglePlay() {
        val room = room ?: return
        if (!canControl) return
        say(Playback(!room.playback.playing, currentSeconds(), sharedMs))
    }

    fun move(seconds: Double) {
        val room = room ?: return
        if (!canControl) return
        val from = currentSeconds()
        val to = min(max(0.0, from + seconds), max(0.0, (length ?: (from + seconds)) - 1))
        say(Playback(room.playback.playing, to, sharedMs))
    }

    fun startOver() {
        if (canControl) say(Playback(true, 0.0, sharedMs))
    }

    fun skip() {
        val room = room ?: return
        if (!canSkip) return
        if (keeps) advance() else sendQueue(mapOf("skip" to mapOf("run" to room.run.id)))
    }

    fun pickAudio(id: Long) {
        picks["audio"] = id
        reload(audio.map { it.copy(picked = it.id == id) }, subtitles)
    }

    fun pickSubtitle(id: Long) {
        picks["subtitle"] = id
        reload(audio, subtitles.map { it.copy(picked = it.id == id) })
    }

    private fun reload(keptAudio: List<Track>? = null, keptSubtitles: List<Track>? = null) {
        if (!open || room == null) return
        val heldAudio = keptAudio ?: audio
        val heldSubtitles = keptSubtitles ?: subtitles
        releaseMedia()
        audio = heldAudio
        subtitles = heldSubtitles
        load()
    }

    private fun say(playback: Playback) {
        changeRoom { it.playback = playback }
        sendInput(mapOf("playback" to mapOf("playing" to playback.playing, "position" to playback.position, "at" to (playback.at ?: sharedMs).toLong())))
        sync()
    }

    private fun nextSeq(): Long {
        seq = max(seq + 1, nowMs)
        return seq.toLong()
    }

    private fun sendInput(input: Any) {
        val server = model.openServer?.id ?: return
        val number = nextSeq()
        val kind = (input as? String) ?: (input as? Map<*, *>)?.keys?.firstOrNull()?.toString() ?: "other"
        scope.launch {
            try {
                model.send("send_activity_input", mapOf("serverId" to server, "seq" to number, "input" to input))
                Log.i(LOG, "sent $kind")
            } catch (problem: Exception) {
                Log.e(LOG, "could not send $kind: $problem")
            }
        }
    }

    private fun sendQueue(change: Map<String, Any?>) {
        val server = model.openServer?.id ?: return
        val number = nextSeq()
        val kind = change.keys.firstOrNull() ?: "other"
        scope.launch {
            try {
                model.send("send_activity_queue", mapOf("serverId" to server, "seq" to number, "change" to change))
                Log.i(LOG, "sent queue $kind")
            } catch (problem: Exception) {
                Log.e(LOG, "could not send queue $kind: $problem")
            }
        }
    }

    fun hear(payload: String) {
        val current = room ?: return
        val heard = Json.parse(payload) ?: return
        if (heard["server"]?.text != model.openServer?.id || heard["channel"]?.text != model.listening?.id) return
        val by = heard["by"]?.text ?: return
        val input = heard["input"] ?: return
        val theirs = heard["seq"]?.number
        if (by == model.me && theirs != null) seq = max(seq, theirs)
        val copy = current.copy()
        val result = copy.hear(input, by, theirs)
        room = copy
        Log.i(LOG, "heard ${input.kind} from ${nameOf(by)}: $result, playing ${copy.playback.playing} at ${copy.playback.position}")
        when (result) {
            WatchRoom.Heard.PlaybackChanged, WatchRoom.Heard.LateJoiner -> {
                if (!synced) {
                    syncWait?.cancel()
                    synced = true
                }
                sync()
                if (result == WatchRoom.Heard.LateJoiner && keeps) {
                    sendInput(copy.syncWire(sharedMs))
                    if (copy.queue.isNotEmpty()) sendLineup()
                }
            }
            WatchRoom.Heard.People, WatchRoom.Heard.Rejoined -> {
                if (keeps && input.text == "join") {
                    sendInput(copy.syncWire(sharedMs))
                    if (copy.queue.isNotEmpty()) sendLineup()
                }
            }
            is WatchRoom.Heard.Asked -> keep(result.change, by)
            WatchRoom.Heard.Ignored, WatchRoom.Heard.Lineup -> Unit
        }
    }

    fun plexLinked() {
        if (!open || stage != Stage.PlexSignIn) return
        loaded = null
        load()
    }

    fun heardSpeaking(payload: String) {
        val heard = Json.parse(payload) ?: return
        val user = heard["user"]?.text ?: return
        if (user == model.me) return
        val speaking = heard["speaking"]?.flag ?: false
        if (speaking && !talking.contains(user)) talking.add(user)
        else if (!speaking) talking.remove(user)
    }

    companion object {
        private const val LOG = "commy.watch"
        private const val QUALITY_KEY = "watch.quality"
        const val PLEX_REPORT_EVERY = 10.0
        const val BETWEEN_VIDEOS = 4.0
        const val HAND_OVER_WAIT = 10.0
        const val ARRIVAL_WINDOW_MS = 15_000L
        const val SYNC_WAITS = 6.0
        const val SYNC_ASKS = 3
        const val PLEX_RETRIES = 2
        const val PLEX_RETRY_WAIT = 3.0
        const val CANT_PLAY = "Google TV can't play this kind of file."
        val qualities = listOf(
            Quality("Original", null, null),
            Quality("1080p", 20_000, 1080),
            Quality("720p", 4_000, 720),
            Quality("480p", 1_500, 480),
        )

        fun secureAddress(text: String): String? {
            val trimmed = text.trim()
            val parsed = runCatching { URI(trimmed) }.getOrNull() ?: return null
            val scheme = parsed.scheme?.lowercase() ?: return null
            if (scheme != "https" && scheme != "http") return null
            if (parsed.host.isNullOrEmpty()) return null
            return "https" + trimmed.substring(scheme.length)
        }

        fun words(error: Throwable?): String {
            var cause = error
            while (cause != null) {
                when (cause) {
                    is HttpDataSource.InvalidResponseCodeException ->
                        return if (cause.responseCode == 403 || cause.responseCode == 401) "The site wouldn't let Google TV play this video."
                        else "The site wouldn't hand this video to Google TV."
                    is javax.net.ssl.SSLException -> return "This link's site doesn't offer a secure address, so Google TV won't open it."
                    is HttpDataSource.HttpDataSourceException, is java.io.IOException -> if (cause !is androidx.media3.common.ParserException) return "Google TV couldn't reach this link."
                }
                cause = cause.cause
            }
            return CANT_PLAY
        }
    }
}
