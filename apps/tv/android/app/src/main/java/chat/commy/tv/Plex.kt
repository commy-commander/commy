package chat.commy.tv

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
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
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter

object PlexLook {
    val ground = Color(0xFF161B38)
    val surface = Color(0xFF1F2547)
    val key = Color(0xFF4A5CFF)
    val lit = Color(0xFF8B9BFF)
    val text = Color(0xFFEEF0FA)
    val muted = Color(0xFFAAB1D3)
    val dim = Color(0x610C0F24)
    const val POSTER_W = 250
    const val POSTER_H = 375
    const val WIDE_W = 520
    const val WIDE_H = 292

    val sorts = listOf(
        "title" to "Title",
        "added" to "Recently added",
        "released" to "Release date",
        "rating" to "Rating",
        "runtime" to "Runtime",
        "watched" to "Recently watched",
    )

    val statuses = listOf("all" to "All", "unwatched" to "Unwatched", "in_progress" to "In progress", "watched" to "Watched")

    private val clockFormat = DateTimeFormatter.ofPattern("h:mm a")

    fun ends(afterMs: Long, now: Instant = Instant.now(), zone: ZoneId = ZoneId.systemDefault()): String =
        clockFormat.withZone(zone).format(now.plusMillis(afterMs))

    fun seen(item: PlexItem): Boolean {
        if (item.watched) return true
        val episodes = item.episodes ?: return false
        return episodes > 0 && (item.watchedEpisodes ?: 0) >= episodes
    }

    fun cardMeta(item: PlexItem, flat: Boolean): String {
        val words = plainMeta(item, flat)
        if (!seen(item) || item.leftMs != null) return words
        return if (words.isEmpty()) "Watched" else "Watched · $words"
    }

    private fun plainMeta(item: PlexItem, flat: Boolean): String {
        if (flat && item.isEpisode) {
            val parts = mutableListOf<String>()
            if (item.season != null && item.index != null) parts += "S${item.season} E${item.index}"
            val left = item.leftMs
            parts += if (left != null) "${PlexItem.runtime(left) ?: "1 min"} left" else item.name
            return parts.joinToString(" · ")
        }
        val left = item.leftMs
        if (flat && left != null) return "${PlexItem.runtime(left) ?: "1 min"} left"
        return when (item.kind) {
            "playlist" -> "Playlist"
            "collection" -> "Collection"
            else -> item.detail
        }
    }

    fun showWords(episode: PlexItem): String {
        val verb = if (episode.resumeAt == null) "Watch" else "Resume"
        val season = episode.season
        val index = episode.index
        return if (season != null && index != null) "$verb S$season E$index together" else "$verb together"
    }

    fun facts(item: PlexItem): List<String> {
        val parts = mutableListOf<String>()
        item.year?.let { parts += it.toString() }
        when {
            item.isShow -> item.seasons?.let { parts += if (it == 1) "1 season" else "$it seasons" }
            item.isGroup -> {
                parts += if (item.kind == "playlist") "Playlist" else "Collection"
                item.count?.let { parts += if (it == 1) "1 title" else "$it titles" }
            }
            else -> PlexItem.runtime(item.durationMs)?.let { parts += it }
        }
        item.contentRating?.takeIf { it.isNotEmpty() }?.let { parts += it }
        item.rating?.takeIf { it > 0 }?.let { parts += "★ %.1f".format(it) }
        item.resolution?.takeIf { it.isNotEmpty() }?.let { parts += if (it.all(Char::isDigit)) "${it}p" else it.uppercase() }
        if (item.genres.isNotEmpty()) parts += item.genres.take(2).joinToString(", ")
        return parts
    }

    fun episodeWords(item: PlexItem): String {
        val parts = mutableListOf<String>()
        item.aired?.let { parts += it }
        val left = item.leftMs
        if (left != null && item.resumeAt != null) parts += "${PlexItem.runtime(left) ?: "1 min"} left"
        return parts.joinToString(" · ")
    }

    fun credits(item: PlexItem): String {
        val names = item.cast.take(3).map { it.name }
        return listOfNotNull(
            names.takeIf { it.isNotEmpty() }?.joinToString(", "),
            item.directors.takeIf { it.isNotEmpty() }?.let { "Directed by ${it.take(2).joinToString(", ")}" },
        ).joinToString(" · ")
    }
}

sealed class PlexAsk {
    data class Item(val item: PlexItem) : PlexAsk()
    data class Genres(val section: PlexSection, val genres: List<PlexChoice>) : PlexAsk()
    data object Sort : PlexAsk()
    data object Server : PlexAsk()
    data class Problem(val words: String) : PlexAsk()
    data class Filter(val section: PlexSection) : PlexAsk()
    data class PageMore(val item: PlexItem, val shelf: PlexLibrary.Shelf) : PlexAsk()
}

@Composable
fun PlexScreen(connectOnly: Boolean = false, onDone: () -> Unit) {
    val model = LocalModel.current
    val library = model.plex
    val theater = model.theater
    val scope = rememberCoroutineScope()
    var ask by remember { mutableStateOf<PlexAsk?>(null) }
    val canStart = theater.room == null || theater.mine
    val canQueue = theater.room != null && theater.takesPlex
    val listenBlocks = theater.room != null && !theater.mine && !theater.takesPlex
    val listenWords = "Listen together is on in this room. Plex titles can be added once it ends."

    LaunchedEffect(Unit) { library.open() }
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { library.close() } }
    LaunchedEffect(library.link) { if (connectOnly && library.link == PlexLibrary.Link.Linked) onDone() }

    fun later(words: String) {
        scope.launch {
            delay(450)
            ask = PlexAsk.Problem(words)
        }
    }

    fun start(item: PlexItem, seconds: Double) {
        if (listenBlocks) {
            ask = PlexAsk.Problem(listenWords)
            return
        }
        val server = library.server?.id ?: return
        scope.launch {
            val refusal = theater.playPlex(server, item.key, item.title, seconds)
            if (refusal != null) later(refusal) else onDone()
        }
    }

    fun startAll(items: List<PlexItem>) {
        val playable = items.filter { it.playable }
        val first = playable.firstOrNull()
        val server = library.server?.id
        if (first == null || server == null) {
            ask = PlexAsk.Problem("Nothing in here can be played.")
            return
        }
        if (listenBlocks) {
            ask = PlexAsk.Problem(listenWords)
            return
        }
        scope.launch {
            val refusal = theater.playPlex(server, first.key, first.title, first.resumeAt ?: 0.0)
            if (refusal != null) {
                later(refusal)
                return@launch
            }
            for (item in playable.drop(1)) if (theater.queuePlex(server, item.key, item.title) != null) break
            onDone()
        }
    }

    fun queue(item: PlexItem) {
        val refusal = theater.queuePlex(library.server?.id ?: "", item.key, item.title)
        if (refusal != null) later(refusal) else onDone()
    }

    fun queueAll(items: List<PlexItem>) {
        val playable = items.filter { it.playable }
        if (playable.isEmpty()) {
            ask = PlexAsk.Problem("Nothing in here can be played.")
            return
        }
        var added = 0
        for (item in playable) {
            val refusal = theater.queuePlex(library.server?.id ?: "", item.key, item.title)
            if (refusal != null) {
                if (added == 0) later(refusal)
                break
            }
            added += 1
        }
        if (added > 0) onDone()
    }

    fun pick(item: PlexItem) {
        when {
            item.hasPage -> library.openPage(item)
            item.playable && listenBlocks -> ask = PlexAsk.Problem(listenWords)
            item.playable -> ask = PlexAsk.Item(item)
            else -> library.openInside(item)
        }
    }

    fun chooseGenre(section: PlexSection) {
        scope.launch {
            val genres = library.choices(section, "genre")
            ask = if (genres.isEmpty()) PlexAsk.Problem("Plex has no categories for ${section.title}.") else PlexAsk.Genres(section, genres)
        }
    }

    fun refilter(change: (PlexFilters) -> PlexFilters) {
        val filters = library.shelves.lastOrNull()?.filters ?: return
        library.refilter(change(filters))
    }

    BackHandler { if (library.shelves.isEmpty()) onDone() else library.back() }

    val current = ask
    if (current is PlexAsk.Filter) {
        PlexFilterSheet(current.section, library.shelves.lastOrNull()?.filters ?: PlexFilters(), onClose = { ask = null }) { chosen ->
            ask = null
            library.refilter(chosen)
        }
        return
    }

    Box(Modifier.fillMaxSize()) {
        HomeSky()
        when (library.link) {
            PlexLibrary.Link.Checking -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Spinner() }
            PlexLibrary.Link.Missing -> PlexConnect(library)
            PlexLibrary.Link.Linked -> {
                val shelf = library.shelves.lastOrNull()
                if (shelf != null && shelf.isPage) {
                    PlexPage(
                        shelf = shelf,
                        canStart = canStart,
                        canQueue = canQueue,
                        pick = ::pick,
                        start = ::start,
                        startAll = ::startAll,
                        queue = ::queue,
                        queueAll = ::queueAll,
                        more = { item -> ask = PlexAsk.PageMore(item, shelf) },
                    )
                } else {
                    Column(Modifier.fillMaxSize()) {
                        PlexNav(library, chooseServer = { ask = PlexAsk.Server })
                        if (shelf != null) {
                            PlexShelfView(library, shelf, ::pick, filter = { ask = PlexAsk.Filter(it) }, genres = ::chooseGenre, sort = { ask = PlexAsk.Sort })
                        } else {
                            PlexHome(library, ::pick)
                        }
                    }
                }
            }
        }
        when (current) {
            is PlexAsk.Item -> {
                val item = current.item
                val choices = buildList {
                    if (canStart) {
                        val resume = item.resumeAt
                        if (resume != null) {
                            add(Choice("Resume together from ${TheaterWords.clock(resume)}") { start(item, resume) })
                            add(Choice("Start over together") { start(item, 0.0) })
                        } else {
                            add(Choice("Watch together") { start(item, 0.0) })
                        }
                    }
                    if (canQueue) add(Choice("Add to Up next") { queue(item) })
                }
                Sheet(item.title, onClose = { ask = null }, choices = choices)
            }
            is PlexAsk.Genres -> Sheet(
                "Categories",
                onClose = { ask = null },
                choices = listOf(Choice("All categories") { refilter { it.copy(genre = null) } }) +
                    current.genres.map { genre -> Choice(genre.count?.let { "${genre.title} ($it)" } ?: genre.title) { refilter { it.copy(genre = genre) } } },
            )
            PlexAsk.Sort -> Sheet(
                "Sort by",
                onClose = { ask = null },
                choices = PlexLook.sorts.map { (value, words) ->
                    Choice(if (library.shelves.lastOrNull()?.filters?.sort == value) "$words (now)" else words) { refilter { it.copy(sort = value) } }
                },
            )
            PlexAsk.Server -> Sheet(
                "Plex server",
                onClose = { ask = null },
                choices = library.servers.map { server ->
                    Choice(if (server.id == library.server?.id) "${server.name} (open now)" else server.name) { scope.launch { library.choose(server) } }
                },
            )
            is PlexAsk.Problem -> Sheet("That didn't work", onClose = { ask = null }, choices = emptyList(), message = current.words, cancel = "OK")
            is PlexAsk.PageMore -> {
                val item = current.item
                val shelf = current.shelf
                val seen = PlexLook.seen(item)
                val choices = buildList {
                    if (!item.isGroup) add(Choice(if (seen) "Mark unwatched" else "Mark watched") {
                        scope.launch { library.mark(item, !seen)?.let(::later) }
                    })
                    if (item.isShow && canQueue && shelf.episodes.isNotEmpty()) add(Choice("Add this season to Up next") { queueAll(shelf.episodes) })
                    if (item.isGroup && canStart) add(Choice("Shuffle together") { startAll(shelf.items.shuffled()) })
                }
                Sheet(item.name, onClose = { ask = null }, choices = choices)
            }
            else -> Unit
        }
    }
}

@Composable
private fun PlexNav(library: PlexLibrary, chooseServer: () -> Unit) {
    var wanted by remember { mutableStateOf("") }
    val first = library.shelves.firstOrNull()
    val on = when (val kind = first?.kind) {
        null -> "home"
        PlexLibrary.Shelf.Kind.Playlists -> "playlists"
        is PlexLibrary.Shelf.Kind.Library -> if (library.shelves.size == 1) kind.section.key else ""
        else -> ""
    }
    Row(
        Modifier.fillMaxWidth().padding(start = 96.dp, end = 96.dp, top = 54.dp).focusGroup(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        PlexChip("Home", on == "home") { library.goHome() }
        for (section in library.sections) PlexChip(section.title, on == section.key) { library.showSection(section) }
        PlexChip("Playlists", on == "playlists") { library.showPlaylists() }
        Spacer(Modifier.weight(1f))
        WordsField("Search", wanted, { wanted = it }, Modifier.width(420.dp)) {
            library.search(wanted)
            wanted = ""
        }
        val server = library.server
        if (library.servers.size > 1 && server != null) PlexChip(server.name, false, glyph = "stack", onClick = chooseServer)
    }
}

@Composable
fun PlexChip(words: String, on: Boolean, glyph: String? = null, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Pressable(
        onClick = onClick,
        modifier = modifier.height(60.dp),
        still = if (on) PlexLook.text else Color.White.copy(alpha = 0.08f),
        lit = if (on) PlexLook.text else Color.White.copy(alpha = 0.2f),
        scale = 1.06f,
    ) { focused ->
        Row(
            Modifier.height(60.dp).then(if (focused) Modifier.border(4.dp, Color.White, CircleShape) else Modifier).padding(horizontal = 24.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            val ink = if (on) PlexLook.ground else PlexLook.text
            if (glyph != null) Glyph(glyph, 22, ink)
            Words(words, 24, weight = FontWeight.SemiBold, color = ink, lines = 1)
        }
    }
}

@Composable
fun PlexKey(words: String, glyph: String, primary: Boolean = false, iconOnly: Boolean = false, onClick: () -> Unit) {
    Pressable(
        onClick = onClick,
        modifier = Modifier.height(76.dp),
        still = if (primary) PlexLook.key else Color.White.copy(alpha = 0.1f),
        lit = if (primary) PlexLook.key else Color.White.copy(alpha = 0.22f),
        scale = 1.06f,
    ) { focused ->
        Row(
            Modifier
                .height(76.dp)
                .widthIn(min = 76.dp)
                .then(if (focused) Modifier.border(4.dp, Color.White, CircleShape) else Modifier)
                .padding(horizontal = if (iconOnly) 0.dp else 34.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally),
        ) {
            Glyph(glyph, 26, Color.White)
            if (!iconOnly) Words(words, 26, weight = FontWeight.SemiBold, color = Color.White, lines = 1)
        }
    }
}

@Composable
fun PlexPicture(url: String?, movie: Boolean, modifier: Modifier = Modifier, plain: Boolean = false) {
    Box(modifier.background(if (plain) Color.Transparent else PlexLook.surface), contentAlignment = Alignment.Center) {
        if (!plain) Glyph(if (movie) "film" else "tv", 54, PlexLook.muted)
        if (url != null) NetPicture(url, Modifier.fillMaxSize())
    }
}

@Composable
fun PlexWatchedBadge(size: Int = 40) {
    Box(
        Modifier.size(size.dp).background(PlexLook.key, CircleShape).border(maxOf(2, (size * 0.08f).toInt()).dp, Color.White, CircleShape),
        contentAlignment = Alignment.Center,
    ) { Glyph("check", (size * 0.5f).toInt(), Color.White) }
}

@Composable
private fun ProgressBar(share: Double, modifier: Modifier = Modifier) {
    Canvas(modifier.fillMaxWidth().height(6.dp)) {
        val bar = size.height
        drawRoundRect(Color.White.copy(alpha = 0.28f), cornerRadius = androidx.compose.ui.geometry.CornerRadius(bar / 2))
        drawRoundRect(PlexLook.lit, size = androidx.compose.ui.geometry.Size(size.width * share.coerceIn(0.0, 1.0).toFloat(), bar), cornerRadius = androidx.compose.ui.geometry.CornerRadius(bar / 2))
    }
}

@Composable
fun PlexArtFrame(
    width: Int,
    height: Int,
    focused: Boolean,
    progress: Double? = null,
    watched: Boolean = false,
    count: String? = null,
    art: @Composable () -> Unit,
) {
    val shape = RoundedCornerShape(16.dp)
    Box(Modifier.size(width.dp, height.dp).clip(shape).then(if (focused) Modifier.border(4.dp, Color.White, shape) else Modifier)) {
        art()
        if (watched) {
            Box(Modifier.fillMaxSize().background(PlexLook.dim))
            Box(Modifier.align(Alignment.TopEnd).padding(12.dp)) { PlexWatchedBadge(40) }
        }
        if (progress != null) ProgressBar(progress, Modifier.align(Alignment.BottomCenter).padding(12.dp))
        if (count != null && progress == null) {
            Box(Modifier.align(Alignment.BottomStart).padding(12.dp).background(Color(0xC70A0C1E), CircleShape).padding(horizontal = 12.dp, vertical = 5.dp)) {
                Words(count, 18, weight = FontWeight.SemiBold, color = Color.White)
            }
        }
    }
}

@Composable
fun PlexCaption(title: String, meta: String, width: Int) {
    Column(Modifier.width(width.dp).padding(top = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Words(title, 24, weight = FontWeight.SemiBold, color = PlexLook.text, lines = 1)
        Words(meta.ifEmpty { " " }, 20, color = PlexLook.muted, lines = 1)
    }
}

@Composable
fun PlexCardKey(onClick: () -> Unit, content: @Composable (Boolean) -> Unit) {
    Pressable(onClick = onClick, shape = RoundedCornerShape(16.dp), still = Color.Transparent, lit = Color.Transparent, scale = 1.06f) { focused -> content(focused) }
}

@Composable
fun PlexMosaic(pictures: List<String>) {
    Column(Modifier.fillMaxSize().background(PlexLook.ground), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        for (line in 0 until 2) {
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                for (place in 0 until 2) {
                    val at = line * 2 + place
                    Box(Modifier.weight(1f).fillMaxHeight().background(PlexLook.surface)) {
                        pictures.getOrNull(at)?.let { NetPicture(it, Modifier.fillMaxSize()) }
                    }
                }
            }
        }
    }
}

@Composable
fun PlexGroupArt(key: String, art: String?, fill: suspend () -> List<String>) {
    val library = LocalModel.current.plex
    if (art != null) {
        PlexPicture(art, movie = true, modifier = Modifier.fillMaxSize())
    } else {
        LaunchedEffect(key) { if (library.mosaics[key] == null) library.keepMosaic(fill(), key) }
        PlexMosaic(library.mosaics[key] ?: emptyList())
    }
}

@Composable
fun PlexCard(item: PlexItem, wide: Boolean = false, onClick: () -> Unit) {
    val library = LocalModel.current.plex
    val flat = wide || item.isEpisode
    val width = if (flat) PlexLook.WIDE_W else PlexLook.POSTER_W
    val height = if (flat) PlexLook.WIDE_H else PlexLook.POSTER_H
    val picture = (if (flat) item.still else null) ?: item.art ?: item.still
    PlexCardKey(onClick) { focused ->
        Column {
            PlexArtFrame(width, height, focused, progress = if (item.leftMs == null) null else item.progress, watched = PlexLook.seen(item), count = item.count?.toString()) {
                if (item.isGroup) {
                    PlexGroupArt("item ${item.key}", picture) { library.mosaic(item) }
                } else {
                    PlexPicture(picture, movie = !item.isShow && item.kind != "season", modifier = Modifier.fillMaxSize())
                }
            }
            PlexCaption(if (flat && item.isEpisode) item.showTitle ?: item.name else item.name, PlexLook.cardMeta(item, flat), width)
        }
    }
}

@Composable
private fun PlexCategoryCard(genre: PlexChoice, section: PlexSection, onClick: () -> Unit) {
    val library = LocalModel.current.plex
    PlexCardKey(onClick) { focused ->
        Column {
            PlexArtFrame(PlexLook.POSTER_W, PlexLook.POSTER_H, focused, count = genre.count?.toString()) {
                PlexGroupArt("genre ${section.key} ${genre.value}", null) { library.mosaic(genre, section) }
            }
            PlexCaption(genre.title, "Category", PlexLook.POSTER_W)
        }
    }
}

@Composable
private fun PlexShelfTitle(title: String) {
    Words(title, 36, weight = FontWeight.Bold, color = PlexLook.text, family = Type.display)
}

@Composable
private fun PlexHome(library: PlexLibrary, pick: (PlexItem) -> Unit) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 96.dp, end = 96.dp, top = 30.dp, bottom = 80.dp), verticalArrangement = Arrangement.spacedBy(20.dp)) {
        val problem = library.problem
        if (problem != null) {
            item(key = "problem") {
                Column(Modifier.padding(top = 40.dp), verticalArrangement = Arrangement.spacedBy(24.dp)) {
                    Words(problem, 32, color = PlexLook.text)
                    PlexKey("Try again", "next", primary = true) { library.retry() }
                }
            }
        } else if (library.rows.isEmpty()) {
            item(key = "busy") { Box(Modifier.fillMaxWidth().padding(top = 200.dp), contentAlignment = Alignment.Center) { Spinner() } }
        }
        items(library.rows.filter { it.section == null }, key = { "row ${it.id}" }) { row -> PlexRow(library, row, pick) }
        items(library.rows.filter { it.section != null }, key = { "row ${it.id}" }) { row -> PlexRow(library, row, pick) }
        if (library.playlists.isNotEmpty()) {
            item(key = "playlists") {
                PlexShelfRow("Playlists") {
                    items(library.playlists, key = { it.key }) { item -> PlexCard(item) { pick(item) } }
                }
            }
        }
        val section = library.categorySection
        if (section != null && library.categories.isNotEmpty()) {
            item(key = "categories") {
                PlexShelfRow("Categories") {
                    items(library.categories.take(16), key = { it.value }) { genre -> PlexCategoryCard(genre, section) { library.openGenre(genre, section) } }
                }
            }
        }
    }
}

@Composable
private fun PlexShelfRow(title: String, content: androidx.compose.foundation.lazy.LazyListScope.() -> Unit) {
    Column(Modifier.focusGroup()) {
        PlexShelfTitle(title)
        LazyRow(Modifier.bleed(96.dp), horizontalArrangement = Arrangement.spacedBy(40.dp), contentPadding = PaddingValues(horizontal = 96.dp, vertical = 30.dp), content = content)
    }
}

@Composable
private fun PlexRow(library: PlexLibrary, row: PlexLibrary.Row, pick: (PlexItem) -> Unit) {
    when {
        row.busy -> Column {
            PlexShelfTitle(row.title)
            Box(Modifier.height(200.dp).padding(start = 80.dp), contentAlignment = Alignment.CenterStart) { Spinner() }
        }
        row.problem != null -> Column {
            PlexShelfTitle(row.title)
            Words(row.problem, 26, color = PlexLook.muted)
        }
        row.items.isNotEmpty() -> PlexShelfRow(row.title) {
            items(row.items, key = { it.key }) { item -> PlexCard(item, wide = row.section == null) { pick(item) } }
            val section = row.section
            if (section != null) {
                item(key = "everything") {
                    PlexCardKey({ library.showSection(section) }) { focused ->
                        Column {
                            PlexArtFrame(PlexLook.POSTER_W, PlexLook.POSTER_H, focused) {
                                Column(Modifier.fillMaxSize().background(PlexLook.surface), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically)) {
                                    Glyph("grid", 56, PlexLook.lit)
                                    Words("See everything", 26, weight = FontWeight.SemiBold, color = PlexLook.text)
                                }
                            }
                            PlexCaption(section.title, "All titles", PlexLook.POSTER_W)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PlexShelfView(
    library: PlexLibrary,
    shelf: PlexLibrary.Shelf,
    pick: (PlexItem) -> Unit,
    filter: (PlexSection) -> Unit,
    genres: (PlexSection) -> Unit,
    sort: () -> Unit,
) {
    val full = GridItemSpan(Int.MAX_VALUE)
    LazyVerticalGrid(
        columns = GridCells.Adaptive(PlexLook.POSTER_W.dp),
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 96.dp, vertical = 40.dp),
        horizontalArrangement = Arrangement.spacedBy(40.dp),
        verticalArrangement = Arrangement.spacedBy(28.dp),
    ) {
        item(key = "title", span = { full }) { Words(shelf.title, 56, weight = FontWeight.ExtraBold, color = PlexLook.text, family = Type.display, lines = 1) }
        val section = shelf.section
        val filters = shelf.filters
        if (section != null && filters != null) {
            item(key = "tools", span = { full }) {
                val others = filters.words.filter { it != filters.genre?.title }
                Row(Modifier.focusGroup(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                    PlexChip(filters.genre?.title ?: "Categories", filters.genre != null, glyph = "grid") { genres(section) }
                    PlexChip("Collections", false, glyph = "stack") { library.openCollections(section) }
                    PlexChip(if (others.isEmpty()) "Filter" else "Filter (${others.size})", others.isNotEmpty(), glyph = "filter") { filter(section) }
                    PlexChip("Sort: ${PlexLook.sorts.firstOrNull { it.first == filters.sort }?.second ?: "Title"}", false, glyph = "sort", onClick = sort)
                    shelf.total?.let { Words(if (it == 1) "1 title" else "$it titles", 24, color = PlexLook.muted, modifier = Modifier.padding(start = 12.dp)) }
                }
            }
        }
        val problem = shelf.problem
        if (problem != null) {
            item(key = "problem", span = { full }) {
                Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
                    Words(problem, 30, color = PlexLook.text)
                    PlexKey("Back", "back") { library.back() }
                }
            }
        } else if (!shelf.busy && shelf.items.isEmpty()) {
            item(key = "empty", span = { full }) { Words("Nothing here.", 30, color = PlexLook.muted) }
        }
        if (shelf.lists) {
            itemsIndexed(shelf.items, key = { _, it -> it.key }, span = { _, _ -> full }) { _, item ->
                RowKey(onClick = { pick(item) }) { _ -> PlexEpisodeRow(item) }
            }
        } else {
            itemsIndexed(shelf.items, key = { _, it -> it.key }) { at, item ->
                if (at == shelf.items.lastIndex) LaunchedEffect(item.key) { library.loadMore() }
                PlexCard(item) { pick(item) }
            }
        }
        if (shelf.busy) item(key = "busy", span = { full }) { Box(Modifier.padding(vertical = 60.dp), contentAlignment = Alignment.Center) { Spinner() } }
    }
}

@Composable
fun PlexEpisodeRow(item: PlexItem, numbered: Boolean = true, next: Boolean = false) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(28.dp)) {
        Box(Modifier.size(320.dp, 180.dp).clip(RoundedCornerShape(14.dp))) {
            PlexPicture(item.still ?: item.art, movie = true, modifier = Modifier.fillMaxSize())
            val share = item.progress
            if (item.leftMs != null && share != null) ProgressBar(share, Modifier.align(Alignment.BottomCenter).padding(10.dp))
            if (item.watched) {
                Box(Modifier.fillMaxSize().background(PlexLook.dim))
                Box(Modifier.align(Alignment.TopEnd).padding(10.dp)) { PlexWatchedBadge(34) }
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (next) Words("UP NEXT", 18, weight = FontWeight.Bold, color = PlexLook.lit)
            val title = when {
                numbered -> item.label
                item.isEpisode -> "${item.showTitle ?: ""} · ${item.name}"
                else -> item.name
            }
            Words(title, 30, weight = FontWeight.SemiBold, color = PlexLook.text, lines = 1)
            Words(PlexLook.episodeWords(item), 22, color = PlexLook.muted)
            item.summary?.let { Words(it, 22, color = PlexLook.muted, lines = 2) }
        }
        val length = PlexItem.runtime(item.durationMs)
        when {
            item.watched -> Words("✓ Watched", 22, weight = FontWeight.SemiBold, color = PlexLook.lit, modifier = Modifier.padding(end = 20.dp))
            length != null -> Words(length, 22, weight = FontWeight.SemiBold, color = PlexLook.muted, modifier = Modifier.padding(end = 20.dp))
        }
    }
}

@Composable
private fun PlexPage(
    shelf: PlexLibrary.Shelf,
    canStart: Boolean,
    canQueue: Boolean,
    pick: (PlexItem) -> Unit,
    start: (PlexItem, Double) -> Unit,
    startAll: (List<PlexItem>) -> Unit,
    queue: (PlexItem) -> Unit,
    queueAll: (List<PlexItem>) -> Unit,
    more: (PlexItem) -> Unit,
) {
    val library = LocalModel.current.plex
    val base = (shelf.kind as? PlexLibrary.Shelf.Kind.Page)?.item
    val item = shelf.details ?: base ?: PlexItem.stub("", "", "movie", null)
    val next = if (!item.isShow) null else item.nextUp ?: shelf.episodes.firstOrNull { it.leftMs != null } ?: shelf.episodes.firstOrNull { !it.watched }
    val banner = item.banner ?: if (item.isGroup) shelf.items.firstOrNull()?.let { it.banner ?: it.art } else item.art
    Box(Modifier.fillMaxSize().background(PlexLook.ground)) {
        Box(Modifier.fillMaxWidth().height(1080.dp)) {
            PlexPicture(banner, movie = !item.isShow, plain = true, modifier = Modifier.fillMaxSize().then(if (item.banner == null) Modifier.blur(30.dp) else Modifier))
            Box(Modifier.fillMaxSize().background(Brush.horizontalGradient(0f to PlexLook.ground.copy(alpha = 0.97f), 0.38f to PlexLook.ground.copy(alpha = 0.85f), 0.75f to PlexLook.ground.copy(alpha = 0.05f))))
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0.55f to PlexLook.ground.copy(alpha = 0f), 1f to PlexLook.ground)))
        }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 96.dp, end = 96.dp, bottom = 80.dp)) {
            item(key = "hero") {
                Column(Modifier.widthIn(max = 900.dp).heightIn(min = 760.dp).padding(top = 120.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    Words(item.name, 84, weight = FontWeight.ExtraBold, color = PlexLook.text, family = Type.display, lines = 2)
                    Words(PlexLook.facts(item).joinToString("  ·  "), 24, color = PlexLook.muted, lines = 1)
                    if (shelf.busy && shelf.details == null) Spinner()
                    Standing(item, shelf)
                    item.summary?.takeIf { it.isNotEmpty() }?.let { Words(it, 24, color = PlexLook.muted, lines = 4) }
                    Row(Modifier.padding(top = 12.dp).focusGroup(), horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                        when {
                            item.isGroup -> {
                                if (canStart && shelf.items.isNotEmpty()) {
                                    PlexKey("Play all together", "play", primary = true) { startAll(shelf.items) }
                                    PlexKey("Shuffle", "next") { startAll(shelf.items.shuffled()) }
                                }
                                if (canQueue && shelf.items.isNotEmpty()) PlexKey("Add to Up next", "plus", primary = !canStart) { queueAll(shelf.items) }
                            }
                            item.isShow -> {
                                if (next != null) {
                                    if (canStart) PlexKey(PlexLook.showWords(next), "play", primary = true) { start(next, next.resumeAt ?: 0.0) }
                                    if (canQueue) PlexKey("Add to Up next", "plus", primary = !canStart) { queue(next) }
                                }
                                PlexKey("More", "dots", iconOnly = true) { more(item) }
                            }
                            shelf.details != null -> {
                                if (canStart) {
                                    val resume = item.resumeAt
                                    if (resume != null) {
                                        PlexKey("Resume together", "play", primary = true) { start(item, resume) }
                                        PlexKey("Start over", "back") { start(item, 0.0) }
                                    } else {
                                        PlexKey("Watch together", "play", primary = true) { start(item, 0.0) }
                                    }
                                }
                                if (canQueue) PlexKey("Add to Up next", "plus", primary = !canStart) { queue(item) }
                                PlexKey("More", "dots", iconOnly = true) { more(item) }
                            }
                        }
                    }
                    PlexLook.credits(item).takeIf { it.isNotEmpty() }?.let { Words(it, 20, color = PlexLook.muted, lines = 1) }
                }
            }
            val problem = shelf.problem
            if (problem != null && (shelf.details == null || item.isGroup)) {
                item(key = "problem") { Words(problem, 28, color = PlexLook.text, modifier = Modifier.padding(top = 40.dp)) }
            }
            when {
                item.isShow -> {
                    if (shelf.items.size > 1) {
                        item(key = "seasons") {
                            LazyRow(Modifier.bleed(96.dp).focusGroup(), horizontalArrangement = Arrangement.spacedBy(18.dp), contentPadding = PaddingValues(horizontal = 96.dp, vertical = 20.dp)) {
                                items(shelf.items, key = { it.key }) { season -> PlexChip(season.name, season.key == shelf.season) { library.pickSeason(season.key) } }
                            }
                        }
                    }
                    if (shelf.episodesBusy && shelf.episodes.isEmpty()) item(key = "episodes busy") { Box(Modifier.fillMaxWidth().padding(vertical = 60.dp), contentAlignment = Alignment.Center) { Spinner() } }
                    items(shelf.episodes, key = { "episode ${it.key}" }) { episode ->
                        Box(Modifier.padding(top = 12.dp)) { RowKey(onClick = { pick(episode) }) { _ -> PlexEpisodeRow(episode, next = episode.key == next?.key) } }
                    }
                }
                item.isGroup && item.kind == "playlist" -> itemsIndexed(shelf.items, key = { _, it -> "entry ${it.key}" }) { place, entry ->
                    Box(Modifier.padding(top = 12.dp)) {
                        RowKey(onClick = { pick(entry) }) { _ ->
                            Words("${place + 1}", 24, color = PlexLook.muted, modifier = Modifier.width(44.dp))
                            Spacer(Modifier.width(20.dp))
                            PlexEpisodeRow(entry, numbered = false)
                        }
                    }
                }
                shelf.items.isNotEmpty() -> item(key = "related") {
                    PlexShelfRow(if (item.isGroup) "In this collection" else "More like this") {
                        items(shelf.items, key = { it.key }) { entry -> PlexCard(entry) { pick(entry) } }
                    }
                }
            }
            if (item.cast.isNotEmpty()) {
                item(key = "cast") {
                    Box(Modifier.padding(top = 24.dp)) {
                        PlexShelfRow("Cast") {
                            items(item.cast.take(16), key = { it.name + (it.role ?: "") }) { person -> CastCard(person) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CastCard(person: PlexPerson) {
    Column(Modifier.width(180.dp).focusable(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Box(Modifier.size(140.dp).clip(CircleShape).background(PlexLook.surface), contentAlignment = Alignment.Center) {
            Glyph("people", 48, PlexLook.muted)
            person.photo?.let { NetPicture(it, Modifier.fillMaxSize()) }
        }
        Words(person.name, 22, weight = FontWeight.SemiBold, color = PlexLook.text, lines = 1)
        person.role?.let { Words(it, 20, color = PlexLook.muted, lines = 1) }
    }
}

@Composable
private fun Standing(item: PlexItem, shelf: PlexLibrary.Shelf) {
    val episodes = item.episodes
    val left = item.leftMs
    val duration = item.durationMs
    when {
        item.isShow || item.isGroup -> if (episodes != null && episodes > 0 && item.kind != "collection") {
            val watched = minOf(item.watchedEpisodes ?: 0, episodes)
            if (watched >= episodes) Done("$watched of $episodes watched") else Ring(watched.toDouble() / episodes, "$watched of $episodes watched")
        }
        left != null && duration != null && duration > 0 ->
            Ring((duration - left).toDouble() / duration, "${PlexItem.runtime(left) ?: "1 min"} left · ends ${PlexLook.ends(left)}")
        item.watched -> Done("Watched")
        shelf.details != null -> Ring(0.0, "Not watched yet")
    }
}

@Composable
private fun Done(words: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        PlexWatchedBadge(30)
        Words(words, 24, weight = FontWeight.SemiBold, color = PlexLook.text)
    }
}

@Composable
private fun Ring(share: Double, words: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Canvas(Modifier.size(26.dp)) {
            val line = 4.dp.toPx()
            drawCircle(Color.White.copy(alpha = 0.25f), style = Stroke(line))
            drawArc(PlexLook.lit, -90f, 360f * share.coerceIn(0.0, 1.0).toFloat(), false, style = Stroke(line, cap = StrokeCap.Round))
        }
        Words(words, 24, weight = FontWeight.SemiBold, color = PlexLook.text)
    }
}

@Composable
private fun PlexFilterSheet(section: PlexSection, start: PlexFilters, onClose: () -> Unit, done: (PlexFilters) -> Unit) {
    val library = LocalModel.current.plex
    val sounds = LocalModel.current.sounds
    var filters by remember { mutableStateOf(start) }
    var decades by remember { mutableStateOf<List<PlexChoice>>(emptyList()) }
    var ratings by remember { mutableStateOf<List<PlexChoice>>(emptyList()) }
    var resolutions by remember { mutableStateOf<List<PlexChoice>>(emptyList()) }
    androidx.compose.runtime.DisposableEffect(Unit) {
        sounds.panel(true)
        onDispose { sounds.panel(false) }
    }
    LaunchedEffect(section.key) {
        kotlinx.coroutines.coroutineScope {
            val decade = async { library.choices(section, "decade") }
            val rating = async { library.choices(section, "content_rating") }
            val resolution = async { library.choices(section, "resolution") }
            decades = decade.await()
            ratings = rating.await()
            resolutions = resolution.await()
        }
    }
    BackHandler { onClose() }
    Box(Modifier.fillMaxSize()) {
        HomeSky()
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(80.dp), verticalArrangement = Arrangement.spacedBy(40.dp)) {
            item(key = "title") { Words("Filter ${section.title}", 56, weight = FontWeight.ExtraBold, color = PlexLook.text, family = Type.display) }
            item(key = "status") {
                FilterGroup("Watch status") {
                    items(PlexLook.statuses, key = { it.first }) { (value, words) ->
                        FilterPill(words, filters.status == value) { filters = filters.copy(status = value) }
                    }
                }
            }
            if (decades.isNotEmpty()) item(key = "decade") {
                FilterChoices("Decade", decades, filters.decade) { filters = filters.copy(decade = it) }
            }
            if (ratings.isNotEmpty()) item(key = "rating") {
                FilterChoices("Rating", ratings, filters.contentRating) { filters = filters.copy(contentRating = it) }
            }
            if (resolutions.isNotEmpty()) item(key = "quality") {
                FilterChoices("Quality", resolutions, filters.resolution) { filters = filters.copy(resolution = it) }
            }
            item(key = "keys") {
                Row(Modifier.focusGroup(), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
                    PlexKey("Show titles", "check", primary = true) { done(filters) }
                    PlexKey("Clear filters", "close") { filters = PlexFilters(sort = filters.sort) }
                }
            }
        }
    }
}

@Composable
private fun FilterChoices(title: String, list: List<PlexChoice>, picked: PlexChoice?, set: (PlexChoice?) -> Unit) {
    FilterGroup(title) {
        item(key = "any") { FilterPill("Any", picked == null) { set(null) } }
        items(list, key = { it.value }) { choice -> FilterPill(choice.title, picked?.value == choice.value) { set(choice) } }
    }
}

@Composable
private fun FilterGroup(title: String, content: androidx.compose.foundation.lazy.LazyListScope.() -> Unit) {
    Column(Modifier.focusGroup(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Words(title, 28, weight = FontWeight.SemiBold, color = PlexLook.muted)
        LazyRow(Modifier.bleed(80.dp), horizontalArrangement = Arrangement.spacedBy(20.dp), contentPadding = PaddingValues(horizontal = 80.dp, vertical = 20.dp), content = content)
    }
}

@Composable
private fun FilterPill(words: String, on: Boolean, onClick: () -> Unit) {
    PlexChip(words, on, glyph = if (on) "check" else null, onClick = onClick)
}

@Composable
fun PlexConnect(library: PlexLibrary) {
    val code = library.code
    Row(Modifier.fillMaxSize().padding(80.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(90.dp, Alignment.CenterHorizontally)) {
        Box(Modifier.size(420.dp), contentAlignment = Alignment.Center) {
            when {
                code != null -> {
                    val picture = remember(code.url) { qrBitmap(code.url, 372) }
                    Image(picture, null, Modifier.fillMaxSize().background(Color.White, RoundedCornerShape(28.dp)).padding(24.dp), filterQuality = FilterQuality.None)
                }
                library.codeProblem == null -> Spinner()
                else -> Glyph("qr", 160, Tone.muted)
            }
        }
        Column(Modifier.widthIn(max = 900.dp), verticalArrangement = Arrangement.spacedBy(22.dp)) {
            Words("Connect Plex", 60, weight = FontWeight.Bold, color = Tone.header)
            Words("If Plex is already connected in Commy on your phone or computer, it shows up here by itself in a moment.", 30)
            Words("Otherwise scan the code with your phone's camera and sign in to Plex there. This screen moves on when you're done.", 30)
            val problem = library.codeProblem
            if (problem != null) {
                Words(problem, 28, color = Tone.muted)
                Key("Get a new code", "next") { library.newCode() }
            } else if (code != null) {
                Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    Spinner(Modifier.size(36.dp))
                    Words("Waiting for your phone", 28, color = Tone.muted)
                }
            }
            Words("Works with Plex", 24, color = Tone.muted, modifier = Modifier.padding(top = 12.dp))
        }
    }
}
