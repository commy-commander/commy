package chat.commy.tv

import android.content.Context
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.UUID

data class PlexServer(val id: String, val name: String, val owned: Boolean) {
    companion object {
        fun list(reply: String): List<PlexServer> = Json.parse(reply)?.items?.mapNotNull { s ->
            s["id"]?.text?.let { PlexServer(it, s["name"]?.text ?: "", s["owned"]?.flag ?: false) }
        } ?: emptyList()
    }
}

data class PlexSection(val key: String, val title: String, val kind: String) {
    val holdsShows: Boolean get() = kind == "show"
    val holdsVideo: Boolean get() = kind == "movie" || kind == "show"
}

data class PlexPerson(val name: String, val role: String?, val photo: String?)

data class PlexItem(
    val key: String,
    val title: String,
    val name: String,
    val kind: String,
    val playable: Boolean = false,
    val art: String? = null,
    val still: String? = null,
    val durationMs: Long? = null,
    val offsetMs: Long? = null,
    val index: Int? = null,
    val season: Int? = null,
    val year: Int? = null,
    val summary: String? = null,
    val episodes: Int? = null,
    val showKey: String? = null,
    val showTitle: String? = null,
    val watched: Boolean = false,
    val banner: String? = null,
    val rating: Double? = null,
    val contentRating: String? = null,
    val resolution: String? = null,
    val studio: String? = null,
    val aired: String? = null,
    val genres: List<String> = emptyList(),
    val directors: List<String> = emptyList(),
    val cast: List<PlexPerson> = emptyList(),
    val audioLanguages: List<String> = emptyList(),
    val subtitleLanguages: List<String> = emptyList(),
    val watchedEpisodes: Int? = null,
    val seasons: Int? = null,
    val children: Int? = null,
    val nextUp: PlexItem? = null,
) {
    val isMovie: Boolean get() = kind == "movie"
    val isShow: Boolean get() = kind == "show"
    val isGroup: Boolean get() = kind == "playlist" || kind == "collection"
    val isEpisode: Boolean get() = kind == "episode"
    val hasPage: Boolean get() = isMovie || isShow || isGroup || (kind == "season" && showKey != null)
    val count: Int? get() = if (isGroup) children ?: episodes else null

    val leftMs: Long?
        get() {
            if (watched || offsetMs == null || durationMs == null || offsetMs <= 0 || offsetMs >= durationMs) return null
            return durationMs - offsetMs
        }

    val watchedShare: String?
        get() {
            val total = episodes ?: return null
            if (total <= 0) return null
            return "${minOf(watchedEpisodes ?: 0, total)} of $total watched"
        }

    val resumeAt: Double?
        get() {
            val offset = offsetMs ?: return null
            if (offset <= 60_000) return null
            if (durationMs != null && offset + 60_000 > durationMs) return null
            return offset / 1000.0
        }

    val progress: Double?
        get() {
            if (offsetMs == null || durationMs == null || durationMs <= 0 || offsetMs <= 0) return null
            return minOf(1.0, offsetMs.toDouble() / durationMs)
        }

    val label: String get() = if (isEpisode && index != null) "$index. $name" else name

    val detail: String
        get() = when (kind) {
            "episode" -> if (showTitle != null && season != null && index != null) "$showTitle · S$season E$index" else showTitle ?: ""
            "show", "season" -> episodes?.let { if (it == 1) "1 episode" else "$it episodes" } ?: ""
            "collection", "playlist" -> (children ?: episodes)?.let { if (it == 1) "1 title" else "$it titles" } ?: ""
            else -> listOfNotNull(year?.toString(), runtime(durationMs)).joinToString(" · ")
        }

    companion object {
        fun stub(key: String, title: String, kind: String, art: String?): PlexItem = PlexItem(key = key, title = title, name = title, kind = kind, art = art)

        fun runtime(ms: Long?): String? {
            if (ms == null || ms < 60_000) return null
            val minutes = (ms / 60_000).toInt()
            return if (minutes >= 60) "${minutes / 60} h ${minutes % 60} min" else "$minutes min"
        }

        private fun Json.whole(key: String): Int? = this[key]?.number?.toInt()
        private fun Json.long(key: String): Long? = this[key]?.number?.toLong()
        private fun Json.words(key: String): List<String> = this[key]?.items?.mapNotNull { it.text } ?: emptyList()

        fun from(json: Json): PlexItem? {
            val key = json["key"]?.text ?: return null
            return PlexItem(
                key = key,
                title = json["title"]?.text ?: "",
                name = json["name"]?.text ?: json["title"]?.text ?: "",
                kind = json["kind"]?.text ?: "",
                playable = json["playable"]?.flag ?: false,
                art = json["art"]?.text,
                still = json["still"]?.text,
                durationMs = json.long("duration_ms"),
                offsetMs = json.long("offset_ms"),
                index = json.whole("index"),
                season = json.whole("season"),
                year = json.whole("year"),
                summary = json["summary"]?.text,
                episodes = json.whole("episodes"),
                showKey = json["show_key"]?.text,
                showTitle = json["show_title"]?.text,
                watched = json["watched"]?.flag ?: false,
                banner = json["banner"]?.text,
                rating = json["rating"]?.number,
                contentRating = json["content_rating"]?.text,
                resolution = json["resolution"]?.text,
                studio = json["studio"]?.text,
                aired = json["aired"]?.text,
                genres = json.words("genres"),
                directors = json.words("directors"),
                cast = json["cast"]?.items?.mapNotNull { p -> p["name"]?.text?.let { PlexPerson(it, p["role"]?.text, p["photo"]?.text) } } ?: emptyList(),
                audioLanguages = json.words("audio_languages"),
                subtitleLanguages = json.words("subtitle_languages"),
                watchedEpisodes = json.whole("watched_episodes"),
                seasons = json.whole("seasons"),
                children = json.whole("children"),
                nextUp = json["next"]?.let(::from),
            )
        }
    }
}

data class PlexChoice(val value: String, val title: String, val count: Int?)

data class PlexFilters(
    val genre: PlexChoice? = null,
    val decade: PlexChoice? = null,
    val contentRating: PlexChoice? = null,
    val resolution: PlexChoice? = null,
    val status: String = "all",
    val sort: String = "title",
) {
    val wire: Map<String, Any?>
        get() {
            val out = mutableMapOf<String, Any?>("status" to status)
            genre?.let { out["genre"] = it.value }
            decade?.let { out["decade"] = it.value }
            contentRating?.let { out["content_rating"] = it.value }
            resolution?.let { out["resolution"] = it.value }
            return out
        }

    val words: List<String>
        get() {
            val out = listOfNotNull(genre, decade, contentRating, resolution).map { it.title }.toMutableList()
            when (status) {
                "unwatched" -> out += "Unwatched"
                "in_progress" -> out += "In progress"
                "watched" -> out += "Watched"
            }
            return out
        }
}

data class PlexBrowse(val sections: List<PlexSection>, val items: List<PlexItem>, val more: Boolean, val total: Int?, val choices: List<PlexChoice>) {
    companion object {
        fun parse(reply: String): PlexBrowse? {
            val json = Json.parse(reply) as? Json.Fields ?: return null
            return PlexBrowse(
                sections = json["sections"]?.items?.mapNotNull { s -> s["key"]?.text?.let { PlexSection(it, s["title"]?.text ?: "", s["kind"]?.text ?: "") } } ?: emptyList(),
                items = json["items"]?.items?.mapNotNull(PlexItem::from) ?: emptyList(),
                more = json["more"]?.flag ?: false,
                total = json["total"]?.number?.toInt(),
                choices = json["choices"]?.items?.mapNotNull { c -> c["value"]?.text?.let { PlexChoice(it, c["title"]?.text ?: it, c["count"]?.number?.toInt()) } } ?: emptyList(),
            )
        }
    }
}

class PlexLibrary(context: Context, private val scope: CoroutineScope) {
    enum class Link { Checking, Missing, Linked }

    data class Code(val pin: Long, val url: String)

    data class Row(
        val id: String,
        val title: String,
        val section: PlexSection?,
        val items: List<PlexItem> = emptyList(),
        val busy: Boolean = true,
        val problem: String? = null,
    )

    data class Shelf(
        val kind: Kind,
        val id: String = UUID.randomUUID().toString(),
        val items: List<PlexItem> = emptyList(),
        val more: Boolean = false,
        val busy: Boolean = true,
        val problem: String? = null,
        val total: Int? = null,
        val details: PlexItem? = null,
        val episodes: List<PlexItem> = emptyList(),
        val season: String? = null,
        val episodesBusy: Boolean = false,
    ) {
        sealed class Kind {
            data class Library(val section: PlexSection, val filters: PlexFilters) : Kind()
            data class Collections(val section: PlexSection) : Kind()
            data object Playlists : Kind()
            data class Inside(val item: PlexItem) : Kind()
            data class Search(val text: String) : Kind()
            data class Page(val item: PlexItem) : Kind()
        }

        val title: String
            get() = when (kind) {
                is Kind.Library -> kind.section.title
                is Kind.Collections -> "Collections in ${kind.section.title}"
                Kind.Playlists -> "Playlists"
                is Kind.Inside -> if (kind.item.kind == "season") "${kind.item.showTitle ?: ""} · ${kind.item.name}" else kind.item.name
                is Kind.Search -> "Results for “${kind.text}”"
                is Kind.Page -> details?.name ?: kind.item.name
            }

        val lists: Boolean get() = kind is Kind.Inside && kind.item.kind == "season"
        val isPage: Boolean get() = kind is Kind.Page

        val section: PlexSection?
            get() = when (kind) {
                is Kind.Library -> kind.section
                is Kind.Collections -> kind.section
                else -> null
            }

        val filters: PlexFilters? get() = (kind as? Kind.Library)?.filters
    }

    var link by mutableStateOf(Link.Checking)
        internal set
    var code by mutableStateOf<Code?>(null)
        internal set
    var codeProblem by mutableStateOf<String?>(null)
        internal set
    var servers by mutableStateOf<List<PlexServer>>(emptyList())
        internal set
    var server by mutableStateOf<PlexServer?>(null)
        internal set
    val rows = mutableStateListOf<Row>()
    var problem by mutableStateOf<String?>(null)
        internal set
    val shelves = mutableStateListOf<Shelf>()
    var sections by mutableStateOf<List<PlexSection>>(emptyList())
        internal set
    var playlists by mutableStateOf<List<PlexItem>>(emptyList())
        internal set
    var categories by mutableStateOf<List<PlexChoice>>(emptyList())
        internal set
    var categorySection by mutableStateOf<PlexSection?>(null)
        internal set
    val mosaics = mutableStateMapOf<String, List<String>>()

    lateinit var model: TvModel
    private val prefs = context.getSharedPreferences("chat.commy.tv.settings", Context.MODE_PRIVATE)
    private var waiting: Job? = null
    private var turn = 0
    private val arts = mutableMapOf<String, String>()
    private val choiceCache = mutableMapOf<String, List<PlexChoice>>()

    private suspend fun browse(server: String, place: Map<String, Any?>): PlexBrowse? =
        runCatching { PlexBrowse.parse(model.send("plex_browse", mapOf("server" to server, "place" to place))) }.getOrNull()

    private suspend fun browseOrThrow(server: String, place: Map<String, Any?>): PlexBrowse =
        PlexBrowse.parse(model.send("plex_browse", mapOf("server" to server, "place" to place))) ?: throw IllegalStateException("bad reply")

    suspend fun picture(source: WatchSource): String? = when (source) {
        is WatchSource.Youtube -> {
            val video = source.video
            if (video.isNotEmpty() && video.all { it.code < 128 && (it.isLetterOrDigit() || it == '-' || it == '_') }) "https://i.ytimg.com/vi/$video/hqdefault.jpg" else null
        }
        is WatchSource.Plex -> {
            val key = "${source.library}/${source.item}"
            arts[key] ?: if (!reachesPlex()) null else {
                val first = browse(source.library, mapOf("at" to "item", "key" to source.item))?.items?.firstOrNull()
                (first?.still ?: first?.art)?.also { arts[key] = it }
            }
        }
        else -> null
    }

    private suspend fun reachesPlex(): Boolean =
        if (link == Link.Checking) runCatching { model.send("plex_status", emptyMap()) }.getOrNull() == "true" else link == Link.Linked

    suspend fun open() {
        val linked = runCatching { model.send("plex_status", emptyMap()) }.getOrNull() == "true"
        Log.i(LOG, "opened, linked $linked")
        if (linked) {
            becomeLinked()
        } else {
            link = Link.Missing
            servers = emptyList()
            server = null
            rows.clear()
            shelves.clear()
            beginCode()
        }
    }

    fun close() {
        waiting?.cancel()
        waiting = null
    }

    fun forget() {
        close()
        turn += 1
        link = Link.Checking
        code = null
        codeProblem = null
        servers = emptyList()
        server = null
        rows.clear()
        problem = null
        shelves.clear()
        sections = emptyList()
        playlists = emptyList()
        categories = emptyList()
        categorySection = null
        mosaics.clear()
        arts.clear()
        choiceCache.clear()
    }

    fun linkChanged(linked: Boolean) {
        Log.i(LOG, "link changed, linked $linked")
        scope.launch {
            if (linked) {
                if (link != Link.Linked) becomeLinked()
            } else if (link == Link.Linked) {
                open()
            }
        }
    }

    private suspend fun becomeLinked() {
        waiting?.cancel()
        waiting = null
        code = null
        codeProblem = null
        link = Link.Linked
        model.theater.plexLinked()
        if (servers.isEmpty()) loadServers()
    }

    private fun beginCode() {
        waiting?.cancel()
        codeProblem = null
        waiting = scope.launch {
            try {
                val reply = Json.parse(model.send("plex_sign_in", emptyMap()))
                val pin = reply?.get("pin")?.number?.toLong()
                val url = reply?.get("url")?.text
                if (pin == null || url == null) throw IllegalStateException("bad code")
                val fresh = Code(pin, url)
                code = fresh
                repeat(CODE_CHECKS) {
                    delay(2_000)
                    val claimed = runCatching { model.send("plex_sign_in_check", mapOf("pin" to fresh.pin)) }.getOrNull() == "true"
                    if (claimed) {
                        Log.i(LOG, "the code was used")
                        becomeLinked()
                        return@launch
                    }
                }
                code = null
                codeProblem = "That code ran out."
            } catch (stop: CancellationException) {
                throw stop
            } catch (problem: Exception) {
                Log.e(LOG, "no code: $problem")
                codeProblem = "Plex could not be reached. Check that this Google TV is online."
            }
        }
    }

    fun newCode() = beginCode()

    private fun words(error: Throwable): String = TvModel.refusal(error) ?: "Plex could not be reached."

    private suspend fun loadServers() {
        problem = null
        try {
            val found = PlexServer.list(model.send("plex_servers", emptyMap()))
            servers = found
            val chosen = prefs.getString(CHOSEN_SERVER_KEY, null)
            val pick = found.firstOrNull { it.id == chosen } ?: found.firstOrNull { it.owned } ?: found.firstOrNull()
            if (pick == null) {
                problem = "This Plex account has no servers shared with it."
                return
            }
            choose(pick)
        } catch (error: Exception) {
            Log.e(LOG, "no servers: $error")
            problem = words(error)
        }
    }

    fun retry() {
        scope.launch {
            val current = server
            if (servers.isEmpty()) loadServers() else if (current != null) choose(current)
        }
    }

    suspend fun choose(pick: PlexServer) {
        prefs.edit().putString(CHOSEN_SERVER_KEY, pick.id).apply()
        server = pick
        shelves.clear()
        rows.clear()
        sections = emptyList()
        playlists = emptyList()
        categories = emptyList()
        categorySection = null
        mosaics.clear()
        problem = null
        turn += 1
        val mine = turn
        try {
            val found = browseOrThrow(pick.id, mapOf("at" to "libraries"))
            if (mine != turn) return
            val videoSections = found.sections.filter { it.holdsVideo }
            sections = videoSections
            scope.launch { fillGroups(videoSections, pick.id, mine) }
            rows.add(Row("continue", "Continue watching", null))
            videoSections.forEach { rows.add(Row(it.key, "Recently added in ${it.title}", it)) }
            for (row in rows.toList()) {
                val place: Map<String, Any?> = row.section?.let {
                    mapOf("at" to "library", "key" to it.key, "sort" to "added", "unwatched" to false, "shows" to it.holdsShows)
                } ?: mapOf("at" to "continue")
                scope.launch { fill(row.id, place, pick.id, mine) }
            }
        } catch (error: Exception) {
            if (mine != turn) return
            Log.e(LOG, "no libraries: $error")
            problem = words(error)
        }
    }

    private suspend fun fillGroups(sections: List<PlexSection>, server: String, mine: Int) {
        val lists = browse(server, mapOf("at" to "playlists"))?.items ?: emptyList()
        if (mine != turn) return
        playlists = lists
        val first = sections.firstOrNull { !it.holdsShows } ?: sections.firstOrNull() ?: return
        val genres = choices(first, "genre")
        if (mine != turn) return
        categorySection = first
        categories = genres.sortedByDescending { it.count ?: 0 }
    }

    private suspend fun fill(id: String, place: Map<String, Any?>, server: String, mine: Int) {
        val result = runCatching { browseOrThrow(server, place) }
        val at = rows.indexOfFirst { it.id == id }
        if (mine != turn || at < 0) return
        rows[at] = result.fold(
            onSuccess = { rows[at].copy(busy = false, items = it.items) },
            onFailure = { rows[at].copy(busy = false, problem = words(it)) },
        )
    }

    fun openLibrary(section: PlexSection, filters: PlexFilters = PlexFilters()) = push(Shelf(Shelf.Kind.Library(section, filters)))

    fun openCollections(section: PlexSection) = push(Shelf(Shelf.Kind.Collections(section)))

    fun openPlaylists() = push(Shelf(Shelf.Kind.Playlists))

    fun goHome() = shelves.clear()

    fun showSection(section: PlexSection) {
        shelves.clear()
        openLibrary(section)
    }

    fun showPlaylists() {
        shelves.clear()
        openPlaylists()
    }

    fun keepMosaic(pictures: List<String>, key: String) {
        mosaics[key] = pictures
    }

    suspend fun mosaic(item: PlexItem): List<String> {
        val current = server ?: return emptyList()
        val place = if (item.kind == "playlist") mapOf("at" to "playlist_items", "key" to item.key) else mapOf("at" to "children", "key" to item.key)
        return posters(browse(current.id, place)?.items ?: emptyList())
    }

    suspend fun mosaic(genre: PlexChoice, section: PlexSection): List<String> {
        val current = server ?: return emptyList()
        val place = mapOf(
            "at" to "library", "key" to section.key, "start" to 0, "size" to 4, "sort" to "added", "unwatched" to false,
            "shows" to section.holdsShows, "filters" to mapOf("genre" to genre.value, "status" to "all"),
        )
        return posters(browse(current.id, place)?.items ?: emptyList())
    }

    private fun posters(items: List<PlexItem>): List<String> = items.mapNotNull { it.art ?: it.still }.take(4)

    fun openGenre(genre: PlexChoice, section: PlexSection) {
        shelves.clear()
        openLibrary(section, PlexFilters(genre = genre))
    }

    fun openPage(item: PlexItem) {
        val show = item.showKey
        if (item.kind == "season" && show != null) {
            push(Shelf(Shelf.Kind.Page(PlexItem.stub(show, item.showTitle ?: item.title, "show", item.art)), season = item.key))
        } else {
            push(Shelf(Shelf.Kind.Page(item)))
        }
    }

    fun refilter(filters: PlexFilters) {
        val at = shelves.lastIndex
        if (at < 0) return
        val kind = shelves[at].kind as? Shelf.Kind.Library ?: return
        val fresh = Shelf(Shelf.Kind.Library(kind.section, filters))
        shelves[at] = fresh
        scope.launch { load(fresh.id, 0) }
    }

    suspend fun choices(section: PlexSection, field: String): List<PlexChoice> {
        val key = "${server?.id ?: ""} ${section.key} $field"
        choiceCache[key]?.let { return it }
        val current = server ?: return emptyList()
        return try {
            val picked = browseOrThrow(current.id, mapOf("at" to "choices", "key" to section.key, "field" to field)).choices
            choiceCache[key] = picked
            picked
        } catch (error: Exception) {
            Log.e(LOG, "no choices: $error")
            emptyList()
        }
    }

    fun pickSeason(key: String) {
        val at = shelves.lastIndex
        if (at < 0 || !shelves[at].isPage) return
        shelves[at] = shelves[at].copy(season = key)
        val id = shelves[at].id
        scope.launch { loadEpisodes(id) }
    }

    suspend fun mark(item: PlexItem, watched: Boolean): String? {
        val current = server ?: return "Plex could not be reached."
        try {
            model.send("plex_mark", mapOf("server" to current.id, "item" to item.key, "watched" to watched))
        } catch (error: Exception) {
            Log.e(LOG, "could not mark: $error")
            return words(error)
        }
        shelves.lastOrNull()?.takeIf { it.isPage }?.let { loadPage(it.id) }
        return null
    }

    fun openInside(item: PlexItem) = push(Shelf(Shelf.Kind.Inside(item)))

    fun search(text: String) {
        val wanted = text.trim()
        if (wanted.isEmpty()) return
        if (shelves.lastOrNull()?.kind is Shelf.Kind.Search) shelves.removeAt(shelves.lastIndex)
        push(Shelf(Shelf.Kind.Search(wanted)))
    }

    fun back() {
        if (shelves.isNotEmpty()) shelves.removeAt(shelves.lastIndex)
    }

    private fun push(shelf: Shelf) {
        shelves.add(shelf)
        scope.launch { if (shelf.isPage) loadPage(shelf.id) else load(shelf.id, 0) }
    }

    private fun index(id: String): Int = shelves.indexOfFirst { it.id == id }

    private fun update(id: String, change: (Shelf) -> Shelf) {
        val at = index(id)
        if (at >= 0) shelves[at] = change(shelves[at])
    }

    private suspend fun loadPage(id: String) {
        val current = server ?: return
        val shelf = shelves.firstOrNull { it.id == id } ?: return
        val item = (shelf.kind as? Shelf.Kind.Page)?.item ?: return
        if (item.isGroup) {
            val place = if (item.kind == "playlist") mapOf("at" to "playlist_items", "key" to item.key) else mapOf("at" to "children", "key" to item.key)
            val found = browse(current.id, place)
            update(id) { it.copy(busy = false, details = item, items = found?.items ?: emptyList(), problem = if (found == null) "Plex could not be reached." else null) }
            return
        }
        val result = runCatching { browseOrThrow(current.id, mapOf("at" to "details", "key" to item.key)) }
        val found = browse(current.id, mapOf("at" to if (item.isShow) "children" else "similar", "key" to item.key))?.items?.filter { it.key != item.key } ?: emptyList()
        if (index(id) < 0) return
        update(id) { shelf ->
            result.fold(
                onSuccess = { browse -> shelf.copy(busy = false, details = browse.items.firstOrNull(), problem = if (browse.items.isEmpty()) "Plex has nothing more on this title." else null) },
                onFailure = {
                    Log.e(LOG, "no details: $it")
                    shelf.copy(busy = false, problem = if (shelf.details == null) words(it) else shelf.problem)
                },
            )
        }
        if (item.isShow) {
            val now = shelves[index(id)]
            val wanted = now.season
            val next = now.details?.nextUp
            val season = found.firstOrNull { it.key == wanted }
                ?: found.firstOrNull { next?.season != null && it.index == next.season }
                ?: found.firstOrNull { (it.watchedEpisodes ?: 0) < (it.episodes ?: 1) }
                ?: found.firstOrNull()
            update(id) { it.copy(items = found, season = season?.key) }
            loadEpisodes(id)
        } else {
            update(id) { it.copy(items = found) }
        }
    }

    private suspend fun loadEpisodes(id: String) {
        val current = server ?: return
        val at = index(id)
        if (at < 0) return
        val season = shelves[at].season ?: return
        shelves[at] = shelves[at].copy(episodesBusy = true)
        val found = browse(current.id, mapOf("at" to "children", "key" to season))
        val now = index(id)
        if (now < 0 || shelves[now].season != season) return
        shelves[now] = shelves[now].copy(episodesBusy = false, episodes = found?.items ?: emptyList())
    }

    fun loadMore() {
        val at = shelves.lastIndex
        if (at < 0) return
        val shelf = shelves[at]
        if (!shelf.more || shelf.busy) return
        shelves[at] = shelf.copy(busy = true)
        scope.launch { load(shelf.id, shelf.items.size) }
    }

    private fun place(shelf: Shelf, start: Int): Map<String, Any?> = when (val kind = shelf.kind) {
        is Shelf.Kind.Library -> mapOf(
            "at" to "library", "key" to kind.section.key, "start" to start, "size" to 60, "sort" to kind.filters.sort,
            "unwatched" to false, "shows" to kind.section.holdsShows, "filters" to kind.filters.wire,
        )
        is Shelf.Kind.Collections -> mapOf("at" to "collections", "key" to kind.section.key)
        Shelf.Kind.Playlists -> mapOf("at" to "playlists")
        is Shelf.Kind.Page -> mapOf("at" to "details", "key" to kind.item.key)
        is Shelf.Kind.Inside -> mapOf("at" to "children", "key" to kind.item.key)
        is Shelf.Kind.Search -> mapOf("at" to "search", "text" to kind.text, "unwatched" to false)
    }

    private suspend fun load(id: String, start: Int) {
        val current = server ?: return
        val shelf = shelves.firstOrNull { it.id == id } ?: return
        val result = runCatching { browseOrThrow(current.id, place(shelf, start)) }
        update(id) { now ->
            result.fold(
                onSuccess = { found ->
                    val known = now.items.map { it.key }.toSet()
                    now.copy(busy = false, items = now.items + found.items.filter { it.key !in known }, more = found.more, total = found.total ?: now.total, problem = null)
                },
                onFailure = {
                    Log.e(LOG, "could not browse: $it")
                    now.copy(busy = false, problem = words(it), more = false)
                },
            )
        }
    }

    private companion object {
        const val LOG = "commy.plex"
        const val CHOSEN_SERVER_KEY = "plex.server"
        const val CODE_CHECKS = 400
    }
}
