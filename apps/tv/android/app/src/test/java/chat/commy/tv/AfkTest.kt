package chat.commy.tv

import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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

class AfkCore(val replies: MutableMap<String, String>) : TvClient(NoHandle) {
    val asked = mutableListOf<Pair<String, String>>()

    override suspend fun invoke(cmd: String, args: String): String {
        asked += cmd to args
        return replies[cmd] ?: "{}"
    }
    override fun voiceFrame(pcm: List<Short>) = Unit
    override fun close() = Unit
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class AfkTest {
    private val core = AfkCore(mutableMapOf("get_server" to server(listOf("me", "tango"))))
    private lateinit var host: TvHost
    private val model = TvModel(ApplicationProvider.getApplicationContext(), "https://staging.commy.chat", MemoryStore()) { made, _ ->
        host = made
        core
    }

    private fun idle() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(500))

    private fun inMovieNight(people: List<String>) {
        model.stage = Stage.Ready
        model.me = "me"
        model.openServer = ServerInfo.parse(server(people))
        model.listening = model.openServer!!.channels.first { it.id == "v1" }
    }

    @Test
    fun theTvHasCompanyOnlyWhenSomeoneElseIsInTheRoom() {
        inMovieNight(listOf("me", "tango"))
        assertTrue(model.hasCompany)

        inMovieNight(listOf("me"))
        assertFalse(model.hasCompany)
    }

    @Test
    fun startingAMovieAfterAnAfkMoveGoesBackToTheRoomFirst() {
        inMovieNight(listOf("me", "tango"))
        core.replies["get_server"] = server(listOf("tango"), myRoom = "afk")
        host.emit("afk-moved", """{"server":"s1","channel":"afk","name":"AFK"}""")
        idle()
        assertEquals("afk", model.listening?.id)

        val problem = runBlocking { model.theater.playPlex("lib", "42", "Sintel", 0.0) }
        idle()

        assertNull(problem)
        assertEquals("v1", model.listening?.id)
        assertNull(model.voiceProblem)
        val seat = core.asked.indexOfFirst { it.first == "set_voice_channel" && "\"v1\"" in it.second }
        val watch = core.asked.indexOfFirst { it.first == "set_media_watch" }
        assertTrue("asked ${core.asked.map { it.first }}", seat in 0 until watch)
    }

    @Test
    fun aMovieStartedInTheAfkRoomByChoiceStaysThere() {
        inMovieNight(listOf("me"))
        model.openServer = ServerInfo.parse(server(emptyList(), myRoom = "afk"))
        model.listening = model.openServer!!.channels.first { it.id == "afk" }

        runBlocking { model.theater.playPlex("lib", "42", "Sintel", 0.0) }
        idle()

        assertEquals("afk", model.listening?.id)
        assertFalse(core.asked.any { it.first == "set_voice_channel" })
    }

    companion object {
        fun server(people: List<String>, myRoom: String = "v1"): String = """{
            "id":"s1","name":"Comet Club",
            "channels":[
                {"id":"v1","name":"Movie Night","kind":"voice","voice_user_ids":[${people.joinToString(",") { "\"$it\"" }}]},
                {"id":"afk","name":"AFK","kind":"voice","voice_user_ids":[]}
            ],
            "members":[{"id":"me","name":"Juniper","presence":"online","voice_channel":"$myRoom"}]
        }"""
    }
}
