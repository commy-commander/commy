package chat.commy.tv

import androidx.test.core.app.ApplicationProvider
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PlexPictureTest {
    private val film = WatchSource.Plex("lib1", "41", "Night Train")
    private val still = "https://plex.test/photo/41-still.jpg"
    private val found = """{"items":[{"key":"41","title":"Night Train","kind":"movie","art":"https://plex.test/photo/41-art.jpg","still":"$still"}]}"""

    private fun tvWith(core: FakeCore) =
        TvModel(ApplicationProvider.getApplicationContext(), "https://staging.commy.chat", MemoryStore()) { _, _ -> core }

    @Test
    fun aTvThatJoinsARunningVideoShowsItsPictureWithoutOpeningThePlexBrowser() = runBlocking {
        val core = FakeCore(mapOf("plex_status" to "true", "plex_browse" to found))
        val plex = tvWith(core).plex
        assertEquals(PlexLibrary.Link.Checking, plex.link)
        assertEquals(still, plex.picture(film))
        assertTrue("asked ${core.asked}", "plex_status" in core.asked && "plex_browse" in core.asked)
        assertEquals("the browser stays as it was", PlexLibrary.Link.Checking, plex.link)
    }

    @Test
    fun aPictureFoundOnceIsNotAskedForAgain() = runBlocking {
        val core = FakeCore(mapOf("plex_status" to "true", "plex_browse" to found))
        val plex = tvWith(core).plex
        plex.picture(film)
        assertEquals(still, plex.picture(film))
        assertEquals("asked ${core.asked}", 1, core.asked.count { it == "plex_browse" })
    }

    @Test
    fun aTvWithoutPlexKeepsThePlainPictureAndDoesNotAskPlexForIt() = runBlocking {
        val signedOut = FakeCore(mapOf("plex_status" to "false", "plex_browse" to found))
        assertNull(tvWith(signedOut).plex.picture(film))
        assertFalse("asked ${signedOut.asked}", "plex_browse" in signedOut.asked)

        val shownAsMissing = FakeCore(mapOf("plex_status" to "true", "plex_browse" to found))
        val plex = tvWith(shownAsMissing).plex
        plex.link = PlexLibrary.Link.Missing
        assertNull(plex.picture(film))
        assertFalse("asked ${shownAsMissing.asked}", "plex_status" in shownAsMissing.asked || "plex_browse" in shownAsMissing.asked)
    }

    @Test
    fun youTubeVideosKeepTheirOwnPicture() = runBlocking {
        val core = FakeCore(emptyMap())
        assertEquals("https://i.ytimg.com/vi/aqz-KE-bpKQ/hqdefault.jpg", tvWith(core).plex.picture(WatchSource.Youtube("aqz-KE-bpKQ")))
        assertFalse("asked ${core.asked}", "plex_status" in core.asked || "plex_browse" in core.asked)
    }
}
