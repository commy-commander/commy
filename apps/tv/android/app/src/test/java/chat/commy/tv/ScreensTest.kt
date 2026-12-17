package chat.commy.tv

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.pressKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import uniffi.commy_tv.NoHandle
import uniffi.commy_tv.TvClient

class FakeCore(private val replies: Map<String, String>, private val slow: Set<String> = emptySet()) : TvClient(NoHandle) {
    val asked = mutableListOf<String>()

    override suspend fun invoke(cmd: String, args: String): String {
        asked += cmd
        if (cmd in slow) kotlinx.coroutines.delay(300)
        return replies[cmd] ?: "{}"
    }
    override fun voiceFrame(pcm: List<Short>) = Unit
    override fun close() = Unit
}

object Fixtures {
    const val SERVER = """{
        "id":"s1","name":"Comet Club",
        "channels":[
            {"id":"c0","name":"Hangout","kind":"category","position":1},
            {"id":"t1","name":"general","kind":"text","topic":"Say hi and share what you're watching","position":1},
            {"id":"t2","name":"movie-picks","kind":"text","position":2},
            {"id":"v1","name":"Movie Night","kind":"voice","parent":"c0","voice_users":["Tango","Biscuit","Juniper"],"voice_user_ids":["tango","biscuit","me"],"voice_muted":[false,true,false],
             "activity":{"id":"w1","starter":"tango","kind":{"watch":{"source":{"link":{"url":"https://media.test/Paper_Comets_Finale_Night.mp4"}}}}}},
            {"id":"v2","name":"Lounge","kind":"voice","parent":"c0"}
        ],
        "members":[
            {"id":"tango","name":"Tango","presence":"online","voice_channel":"v1"},
            {"id":"biscuit","name":"Biscuit","presence":"online","custom_status":"Making popcorn"},
            {"id":"me","name":"Juniper","presence":"online"},
            {"id":"pebble","name":"Pebble","presence":"idle"},
            {"id":"moss","name":"Moss","presence":"offline"}
        ],
        "screen_shares":[{"user":"biscuit","name":"Biscuit","channel":"v1"}]
    }"""

    const val MESSAGES = """[
        {"id":"m1","author_id":"tango","author_name":"Tango","content":"Finale starts at 8, who's in?","created_at":"2026-12-07T17:10:00Z"},
        {"id":"m2","author_id":"biscuit","author_name":"Biscuit","content":"Saved you a cookie for the race","created_at":"2026-12-07T17:11:00Z","reactions":[{"emoji":"🍪","count":2,"users":["me","tango"]}]},
        {"id":"m3","author_id":"me","author_name":"Juniper","content":"Count me in, bringing snacks","created_at":"2026-12-07T17:12:00Z","edited":true},
        {"id":"m4","author_id":"pebble","author_name":"Pebble","content":"","created_at":"2026-12-07T17:13:00Z","sealed":true}
    ]"""

    const val DMS = """[{"user":"biscuit","name":"Biscuit","last_message":"See you at the finish line","last_at":"2026-12-07T17:11:00Z","kind":"inbox"}]"""

    const val DM_MESSAGES = """[
        {"id":"d1","from":"biscuit","from_name":"Biscuit","content":"Saved you a cookie for the race","created_at":"2026-12-07T17:10:00Z"},
        {"id":"d2","from":"me","from_name":"Juniper","outgoing":true,"content":"You're the best! Saving you the front row seat","created_at":"2026-12-07T17:11:00Z"}
    ]"""

    val replies = mapOf(
        "get_server" to SERVER,
        "get_messages" to MESSAGES,
        "list_dm_threads" to DMS,
        "get_dm_messages" to DM_MESSAGES,
        "list_servers" to """[{"id":"s1","name":"Comet Club","member_count":5}]""",
    )
}

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], qualifiers = "w960dp-h540dp-land-xhdpi")
class ScreensTest {
    @get:Rule
    val compose = createComposeRule()

    private lateinit var model: TvModel
    private val server get() = ServerInfo.parse(Fixtures.SERVER)!!
    private val row = ServerRow("s1", "Comet Club", 5, null)

    @Before
    fun setUp() {
        model = modelWith(emptyMap())
    }

    private fun modelWith(more: Map<String, String>): TvModel =
        TvModel(ApplicationProvider.getApplicationContext(), "https://staging.commy.chat", MemoryStore()) { _, _ -> FakeCore(Fixtures.replies + more) }

    private fun show(name: String, content: @androidx.compose.runtime.Composable () -> Unit = { RootView() }) {
        compose.setContent {
            CompositionLocalProvider(LocalModel provides model) { TvScale { content() } }
        }
        compose.waitForIdle()
        compose.mainClock.advanceTimeBy(1_500)
        compose.onRoot().captureRoboImage("build/outputs/roborazzi/screens/$name.png")
    }

    private fun signedIn() {
        model.stage = Stage.Ready
        model.me = "me"
        model.myName = "Juniper"
        model.servers = listOf(row)
        model.dmThreads = DmThread.list(Fixtures.DMS)
    }

    private fun inServer() {
        signedIn()
        model.openServer = server
        model.openChannel = server.channels.first { it.id == "t1" }
        model.messages = MessageInfo.list(Fixtures.MESSAGES)
    }

    @Test
    fun signedOut() {
        model.stage = Stage.SignedOut(null)
        show("01-signed-out")
    }

    @Test
    fun signInCode() {
        model.stage = Stage.ShowingCode(SignInCode("WXYZ2345", "https://staging.commy.chat/device?code=WXYZ2345"))
        show("02-sign-in-code")
    }

    @Test
    fun home() {
        signedIn()
        model.live = server.live(row)
        show("03-home")
    }

    @Test
    fun homeOpensOnWhatIsHappeningNow() {
        signedIn()
        model.live = server.live(row)
        show("03b-home-focus")
        val title = "Paper Comets Finale Night"
        compose.onNode(isFocused()).assert(hasText(title, substring = true) or hasAnyDescendant(hasText(title, substring = true)))
    }

    @Test
    fun accountMenu() {
        signedIn()
        show("04-account-menu") {
            RootView()
            Sheet("Signed in as Juniper", {}, listOf(Choice("Turn off click sounds") {}, Choice("Sign out", danger = true) {}))
        }
    }

    @Test
    fun serverChat() {
        inServer()
        show("05-server-chat") { ServerScreen(row) {} }
    }

    @Test
    fun serverPeople() {
        inServer()
        model.showingPeople = true
        show("06-server-people") { ServerScreen(row) {} }
    }

    @Test
    fun confirmBlock() {
        inServer()
        model.safety = SafetyStep.ConfirmBlock(ReportTarget("biscuit", "Biscuit", ReportTarget.Place.Server, serverId = "s1"))
        show("07b-confirm-block") { ServerScreen(row) {} }
    }

    @Test
    fun blockingFinishesAfterTheSheetCloses() {
        val core = FakeCore(Fixtures.replies, slow = setOf("set_blocked"))
        model = TvModel(ApplicationProvider.getApplicationContext(), "https://staging.commy.chat", MemoryStore()) { _, _ -> core }
        inServer()
        model.safety = SafetyStep.ConfirmBlock(ReportTarget("biscuit", "Biscuit", ReportTarget.Place.Server, serverId = "s1"))
        compose.setContent { CompositionLocalProvider(LocalModel provides model) { TvScale { ServerScreen(row) {} } } }
        compose.waitForIdle()
        compose.onRoot().performKeyInput { pressKey(androidx.compose.ui.input.key.Key.DirectionCenter) }
        repeat(30) {
            if (model.safety !is SafetyStep.Done) org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(100))
        }
        assertTrue("asked ${core.asked} safety ${model.safety}", model.safety is SafetyStep.Done)
        assertEquals("Blocked Biscuit", (model.safety as SafetyStep.Done).words)
        assertTrue("set_blocked" in core.asked)
    }

    @Test
    fun reportMenu() {
        inServer()
        model.safety = SafetyStep.Menu(ReportTarget("biscuit", "Biscuit", ReportTarget.Place.Server, serverId = "s1", canMessage = true))
        show("07-report-menu") { ServerScreen(row) {} }
    }

    @Test
    fun voiceRoom() {
        inServer()
        model.room = "v1"
        model.listening = server.channels.first { it.id == "v1" }
        show("08-voice-room") { ServerScreen(row) {} }
    }

    @Test
    fun talkFromPhone() {
        inServer()
        model.room = "v1"
        model.listening = server.channels.first { it.id == "v1" }
        model.phoneTalkHelp = true
        show("09-talk-from-phone") { ServerScreen(row) {} }
    }

    @Test
    fun tvScreenMode() {
        inServer()
        model.room = "v1"
        model.listening = server.channels.first { it.id == "v1" }
        model.screenOnly = true
        show("10-tv-screen") { ServerScreen(row) {} }
    }

    @Test
    fun directMessage() {
        signedIn()
        show("11-direct-message") { DmScreen(model.dmThreads.first()) {} }
    }

    private fun watching(listen: Boolean) {
        inServer()
        val channel = server.channels.first { it.id == "v1" }
        model.listening = channel
        val run = WatchRun("w1", WatchSource.Link("https://media.test/Paper_Comets_Finale_Night.mp4"), "tango", listen)
        val room = WatchRoom(run)
        room.participants = listOf("tango", "biscuit", "me")
        room.playback = Playback(true, 6.0, null)
        room.keep(Json.parse("""{"add":{"source":{"link":{"url":"https://media.test/Encore.mp4"}},"title":"Encore"}}""")!!, "tango")
        model.theater.room = room
        model.theater.stage = Theater.Stage.Ready
        model.theater.time = 366.0
        model.theater.length = 1_440.0
        model.theater.open = true
    }

    @Test
    fun watchTogether() {
        watching(false)
        show("12-watch-together") { TheaterScreen() }
    }

    @Test
    fun listenTogether() {
        watching(true)
        show("13-listen-together") { TheaterScreen() }
    }

    @Test
    fun youtubeItem() {
        watching(false)
        model.theater.stage = Theater.Stage.Youtube("abc123")
        show("14-youtube") { TheaterScreen() }
    }

    @Test
    fun screenShare() {
        inServer()
        model.watching = Watch(Feed.Screen, "biscuit", "Biscuit")
        show("15-screen-share") { StreamScreen(model.watching!!) }
    }

    @Test
    fun plexConnect() {
        model = modelWith(mapOf("plex_sign_in" to """{"pin":1,"url":"https://plex.tv/link/abc"}""", "plex_sign_in_check" to "false"))
        inServer()
        show("16-plex-connect") { PlexScreen {} }
    }

    @Test
    fun plexPage() {
        model = modelWith(mapOf("plex_status" to "true"))
        inServer()
        val film = PlexItem(
            key = "f1",
            title = "Paper Comets",
            name = "Paper Comets",
            kind = "movie",
            playable = true,
            year = 2025,
            durationMs = 5_820_000,
            offsetMs = 1_800_000,
            contentRating = "PG",
            rating = 8.1,
            resolution = "1080",
            genres = listOf("Adventure", "Family"),
            summary = "A crew of paper airplane racers chase one last comet across the night sky.",
            directors = listOf("Rowan Vale"),
            cast = listOf(PlexPerson("Ari Moss", "Pilot", null), PlexPerson("Bea Lark", "Navigator", null)),
        )
        model.plex.link = PlexLibrary.Link.Linked
        model.plex.shelves.add(PlexLibrary.Shelf(PlexLibrary.Shelf.Kind.Page(film), busy = false, details = film))
        show("17-plex-page") { PlexScreen {} }
    }
}
