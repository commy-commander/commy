package chat.commy.tv

import kotlin.math.abs
import kotlin.math.max

sealed class WatchSource {
    data class Link(val url: String) : WatchSource()
    data class File(val name: String) : WatchSource()
    data class Youtube(val video: String) : WatchSource()
    data class Plex(val library: String, val item: String, val title: String) : WatchSource()

    fun title(listen: Boolean): String = when (this) {
        is Plex -> title.ifEmpty { if (listen) "Song" else "Video" }
        is Youtube -> "YouTube video"
        is File -> tidy(name)
        is Link -> {
            val file = url.split('?', '#').first()
            val last = file.split('/').lastOrNull { it.isNotEmpty() } ?: url
            tidy(runCatching { java.net.URLDecoder.decode(last.replace("+", "%2B"), "UTF-8") }.getOrDefault(last))
        }
    }

    companion object {
        val endings = listOf("mp4", "m4v", "mov", "webm", "ogg", "oga", "mp3", "m4a", "aac", "opus", "flac", "wav")

        fun of(wire: Json?, media: Json?): WatchSource? {
            val library = media?.get("library")?.text
            val item = media?.get("item")?.text
            if (media != null && media["provider"]?.text == "plex" && library != null && item != null) {
                return Plex(library, item, media["title"]?.text ?: "")
            }
            wire?.get("link")?.get("url")?.text?.takeIf { it.isNotEmpty() }?.let { return Link(it) }
            wire?.get("youtube")?.get("video")?.text?.takeIf { it.isNotEmpty() }?.let { return Youtube(it) }
            wire?.get("attachment")?.get("attachment")?.get("filename")?.text?.let { return File(it) }
            return null
        }

        fun tidy(name: String): String {
            val parts = name.split('.')
            if (parts.size <= 1 || parts.last().lowercase() !in endings) return name
            val bare = parts.dropLast(1).joinToString(".").replace('_', ' ').trim()
            return bare.ifEmpty { name }
        }
    }
}

data class WatchRun(val id: String, val source: WatchSource, val starter: String, val listen: Boolean) {
    val title: String get() = source.title(listen)

    companion object {
        fun of(activity: Json?, media: Json?): WatchRun? {
            if (media != null) {
                val id = media["id"]?.text
                val starter = media["starter"]?.text
                val source = WatchSource.of(null, media["media"])
                if (id != null && starter != null && source != null) {
                    return WatchRun(id, source, starter, media["listen"]?.flag ?: false)
                }
            }
            if (activity != null) {
                val id = activity["id"]?.text
                val starter = activity["starter"]?.text
                val source = WatchSource.of(activity["kind"]?.get("watch")?.get("source"), null)
                if (id != null && starter != null && activity["more"]?.get("trivia") == null && source != null) {
                    return WatchRun(id, source, starter, activity["more"]?.text == "listen")
                }
            }
            return null
        }
    }
}

data class Playback(val playing: Boolean = false, val position: Double = 0.0, val at: Double? = null) {
    val held: Boolean get() = !playing && (at ?: 0.0) < 0

    fun target(now: Double): Double {
        if (!playing || at == null || at <= 0) return position
        return position + max(0.0, now - at) / 1000
    }

    companion object {
        const val TOLERANCE = 1.0

        fun needsSeek(current: Double, target: Double): Boolean = abs(current - target) > TOLERANCE

        fun of(wire: Json?): Playback? {
            val position = wire?.get("position")?.number ?: return null
            if (!position.isFinite() || position < 0) return null
            return Playback(
                playing = wire["playing"]?.flag ?: false,
                position = position,
                at = wire["at"]?.number?.takeIf { it != 0.0 },
            )
        }
    }
}

class SharedClock {
    var offsetMs: Double = 0.0
        private set

    fun now(localMs: Double): Double = localMs + offsetMs

    fun heard(answer: Json?) {
        val offset = answer?.get("offset")?.number
        offsetMs = if (offset != null && offset.isFinite() && abs(offset) <= MOST_OFF_MS) offset else 0.0
    }

    companion object {
        const val MOST_OFF_MS = 10 * 60 * 1000.0
        const val REFRESH_MS = 30_000L
    }
}

class QueuedWatch private constructor(
    val slot: Int,
    val source: WatchSource,
    val title: String,
    val by: String,
    private val rawSource: Json?,
    private val rawMedia: Json?,
) {
    val id: Int get() = slot

    fun label(listen: Boolean): String = if (title.isEmpty()) source.title(listen) else WatchSource.tidy(title)

    val sourceWire: Any? get() = rawSource?.plain ?: standIn

    val wire: Map<String, Any?>
        get() {
            val item = mutableMapOf<String, Any?>(
                "slot" to slot,
                "source" to if (rawMedia == null) rawSource?.plain ?: standIn else standIn,
                "title" to title,
                "by" to by,
            )
            if (rawMedia != null) item["media"] = rawMedia.plain
            return item
        }

    override fun equals(other: Any?): Boolean =
        other is QueuedWatch && other.slot == slot && other.source == source && other.title == title && other.by == by &&
            other.rawSource == rawSource && other.rawMedia == rawMedia

    override fun hashCode(): Int = listOf(slot, source, title, by).hashCode()

    companion object {
        const val MOST = 50
        const val TITLE_MOST = 120
        val standIn: Map<String, Any?> get() = mapOf("link" to mapOf("url" to ""))

        fun plain(title: String): String {
            val clean = buildString {
                var at = 0
                while (at < title.length) {
                    val point = title.codePointAt(at)
                    if (Character.getType(point) == Character.CONTROL.toInt()) append(' ') else appendCodePoint(point)
                    at += Character.charCount(point)
                }
            }
            val trimmed = clean.trim(' ', '\t')
            return if (trimmed.codePointCount(0, trimmed.length) <= TITLE_MOST) trimmed
            else trimmed.substring(0, trimmed.offsetByCodePoints(0, TITLE_MOST))
        }

        fun of(wire: Json): QueuedWatch? {
            val slot = wire["slot"]?.number ?: return null
            val by = wire["by"]?.text ?: return null
            if (slot < 0 || by.isEmpty()) return null
            return asked(slot.toInt(), by, wire)
        }

        fun asked(slot: Int, by: String, asked: Json): QueuedWatch? {
            val source = WatchSource.of(asked["source"], asked["media"]) ?: return null
            return QueuedWatch(slot, source, plain(asked["title"]?.text ?: ""), by, asked["source"], asked["media"])
        }
    }
}

class WatchRoom(val run: WatchRun) {
    sealed class Heard {
        data object Ignored : Heard()
        data object People : Heard()
        data object Rejoined : Heard()
        data object PlaybackChanged : Heard()
        data object LateJoiner : Heard()
        data object Lineup : Heard()
        data class Asked(val change: Json) : Heard()
    }

    enum class Kept { Nothing, Lineup, Advance }

    var participants: List<String> = listOf(run.starter)
    var playback = Playback()
    var queue: List<QueuedWatch> = emptyList()
    var playingBy: String? = null
    private var nextSlot = 1
    private val seqs = mutableMapOf<String, Double>()

    fun copy(): WatchRoom {
        val room = WatchRoom(run)
        room.participants = participants
        room.playback = playback
        room.queue = queue
        room.playingBy = playingBy
        room.nextSlot = nextSlot
        room.seqs.putAll(seqs)
        return room
    }

    fun handedTo(next: WatchRun): WatchRoom {
        val room = WatchRoom(next)
        room.participants = listOf(next.starter) + participants.filter { it != next.starter && it != run.starter }
        room.playback = playback
        room.queue = queue
        room.playingBy = playingBy
        room.nextSlot = nextSlot
        room.seqs.putAll(seqs)
        return room
    }

    fun watches(user: String?): Boolean = user != null && participants.contains(user)

    fun maySkip(user: String?): Boolean {
        if (user == null || queue.isEmpty()) return false
        return user == run.starter || user == playingBy
    }

    fun continues(next: WatchRun): Boolean =
        next.listen == run.listen && next.starter == run.starter && queue.firstOrNull()?.source == next.source

    fun carried(next: WatchRun): WatchRoom {
        val room = WatchRoom(next)
        room.participants = listOf(next.starter) + participants.filter { it != next.starter }
        room.queue = queue.drop(1)
        room.playingBy = queue.firstOrNull()?.by
        room.nextSlot = nextSlot
        return room
    }

    val lineupWire: Map<String, Any?> get() = mapOf("lineup" to mapOf("items" to queue.take(QueuedWatch.MOST).map { it.wire }))

    fun syncWire(now: Double): Map<String, Any?> = mapOf(
        "sync" to mapOf(
            "participants" to participants.filter { it != run.starter },
            "players" to emptyList<String>(),
            "board" to List(9) { 0 },
            "playing" to playback.playing,
            "position" to playback.position,
            "at" to (playback.at ?: now).toLong(),
        ),
    )

    fun keep(change: Json, by: String): Kept {
        change["add"]?.let { add ->
            if (!participants.contains(by) || queue.size >= QueuedWatch.MOST) return Kept.Nothing
            val item = QueuedWatch.asked(nextSlot, by, add) ?: return Kept.Nothing
            val source = item.source
            if (source is WatchSource.Plex && (run.listen || source.title.isEmpty())) return Kept.Nothing
            if (source is WatchSource.File) return Kept.Nothing
            nextSlot += 1
            queue = queue + item
            return Kept.Lineup
        }
        change["remove"]?.get("slot")?.number?.let { slot ->
            val at = queue.indexOfFirst { it.slot.toDouble() == slot }
            if (at < 0 || (by != queue[at].by && by != run.starter)) return Kept.Nothing
            queue = queue.filterIndexed { index, _ -> index != at }
            return Kept.Lineup
        }
        change["skip"]?.let { skip ->
            if (skip["run"]?.text != run.id || (by != run.starter && by != playingBy) || queue.isEmpty()) return Kept.Nothing
            return Kept.Advance
        }
        change["finished"]?.let { done ->
            if (done["run"]?.text != run.id || !participants.contains(by) || queue.isEmpty()) return Kept.Nothing
            return Kept.Advance
        }
        return Kept.Nothing
    }

    private fun stale(by: String, seq: Double?): Boolean {
        if (seq == null) return false
        val last = seqs[by]
        if (last != null && seq <= last) return true
        seqs[by] = seq
        return false
    }

    fun hear(input: Json, by: String, seq: Double?): Heard {
        if (stale(by, seq)) return Heard.Ignored
        input["queue"]?.let { change ->
            val lineup = change["lineup"] ?: return Heard.Asked(change)
            if (by != run.starter) return Heard.Ignored
            queue = lineup["items"]?.items?.mapNotNull(QueuedWatch::of) ?: emptyList()
            nextSlot = max(nextSlot, (queue.maxOfOrNull { it.slot } ?: 0) + 1)
            return Heard.Lineup
        }
        if (input.text == "join") {
            if (participants.contains(by)) return Heard.Rejoined
            participants = participants + by
            return Heard.People
        }
        if (input.text == "leave") {
            if (by == run.starter || !participants.contains(by)) return Heard.Ignored
            participants = participants.filter { it != by }
            return Heard.People
        }
        input["playback"]?.let { wire ->
            val heard = Playback.of(wire) ?: return Heard.Ignored
            playback = heard
            if (participants.contains(by)) return Heard.PlaybackChanged
            participants = participants + by
            return Heard.LateJoiner
        }
        input["sync"]?.let { wire ->
            if (by != run.starter) return Heard.Ignored
            val others = wire["participants"]?.items?.mapNotNull { it.text }?.filter { it != run.starter } ?: emptyList()
            participants = listOf(run.starter) + others
            playback = Playback.of(wire) ?: Playback()
            return Heard.PlaybackChanged
        }
        return Heard.Ignored
    }
}
