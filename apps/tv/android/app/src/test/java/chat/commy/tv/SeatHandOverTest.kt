package chat.commy.tv

import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import uniffi.commy_tv.NoHandle
import uniffi.commy_tv.TvClient
import uniffi.commy_tv.TvHost
import java.time.Duration

class SeatCore(val replies: MutableMap<String, String>) : TvClient(NoHandle) {
    val asked = mutableListOf<String>()

    override suspend fun invoke(cmd: String, args: String): String {
        asked += cmd
        if (cmd == "set_media_watch") replies["get_server"] = SeatHandOverTest.server(withRun = true)
        return replies[cmd] ?: "{}"
    }
    override fun voiceFrame(pcm: List<Short>) = Unit
    override fun close() = Unit
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class SeatHandOverTest {
    private val core = SeatCore(mutableMapOf("get_server" to server(withRun = true)))
    private lateinit var host: TvHost
    private val model = TvModel(ApplicationProvider.getApplicationContext(), "https://staging.commy.chat", MemoryStore()) { made, _ ->
        host = made
        core
    }

    private fun idle(until: () -> Boolean) {
        repeat(40) {
            if (!until()) shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        }
    }

    private fun watchingOnTheTvScreen() {
        model.stage = Stage.Ready
        model.me = "me"
        model.openServer = ServerInfo.parse(server(withRun = true))
        model.listening = model.openServer!!.channels.first { it.id == "v1" }
        model.screenOnly = true
        model.theater.reconcile(model.listeningNow)
    }

    @Test
    fun whenThePhoneLeavesTheTvTakesTheSeatAndKeepsTheMovie() {
        watchingOnTheTvScreen()
        assertEquals("r1", model.theater.room?.run?.id)

        core.replies["get_server"] = server(withRun = false)
        host.emit("server-event", "s1")
        idle { core.asked.count { it == "get_server" } >= 1 }
        assertEquals("the run waits for the TV to take the seat", "r1", model.theater.room?.run?.id)

        host.emit("screen-ended", """{"server":"s1","channel":"v1","why":"left"}""")
        idle { "set_media_watch" in core.asked }

        assertFalse("the TV is no longer only the screen", model.screenOnly)
        assertEquals("v1", model.listening?.id)
        assertTrue("asked ${core.asked}", core.asked.indexOf("set_voice_channel") in 0 until core.asked.indexOf("set_media_watch"))
        idle { model.theater.room != null && core.asked.count { it == "send_activity_input" } > 0 }
        assertEquals("r1", model.theater.room?.run?.id)
        assertEquals(null, model.voiceProblem)
    }

    @Test
    fun whenThePhoneJoinsTheTvBecomesTheScreenAndTellsThePhoneWhatIsPlaying() {
        watchingOnTheTvScreen()
        model.screenOnly = false

        host.emit("voice-elsewhere", "s1")
        idle { "set_media_watch" in core.asked }

        assertTrue("the TV is the screen now", model.screenOnly)
        assertTrue("asked ${core.asked}", core.asked.indexOf("set_screen_room") in 0 until core.asked.indexOf("set_media_watch"))
        assertEquals("r1", model.theater.room?.run?.id)
        assertEquals(null, model.voiceProblem)
    }

    @Test
    fun aRunThatIsNotOursIsNotStartedAgain() {
        watchingOnTheTvScreen()
        model.theater.room = model.theater.room!!.let { WatchRoom(it.run.copy(starter = "tango")) }

        host.emit("screen-ended", """{"server":"s1","channel":"v1","why":"left"}""")
        idle { "set_voice_channel" in core.asked }

        assertTrue("set_voice_channel" in core.asked)
        assertFalse("set_media_watch" in core.asked)
    }

    @Test
    fun aWatchHandedOverJustAfterJoiningOpensOnTheTv() {
        model.stage = Stage.Ready
        model.me = "me"
        model.openServer = ServerInfo.parse(server(withRun = false))
        model.listening = model.openServer!!.channels.first { it.id == "v1" }
        model.theater.reconcile(model.listeningNow)
        assertFalse(model.theater.open)

        model.openServer = ServerInfo.parse(server(withRun = true).replace("\"starter\":\"me\"", "\"starter\":\"tango\""))
        model.theater.reconcile(model.listeningNow)

        assertEquals("r1", model.theater.room?.run?.id)
        assertTrue("the movie someone is already playing opens", model.theater.open)
    }

    companion object {
        private const val RUN = """"media_watch":{"id":"r1","starter":"me","started_at":1,"media":{"provider":"plex","library":"lib","item":"42","title":"Sintel"}}"""

        fun server(withRun: Boolean): String = """{
            "id":"s1","name":"Comet Club",
            "channels":[{"id":"v1","name":"Movie Night","kind":"voice","voice_users":["Juniper"],"voice_user_ids":["me"]${if (withRun) ",$RUN" else ""}}],
            "members":[{"id":"me","name":"Juniper","presence":"online","voice_channel":"v1"}]
        }"""
    }
}
