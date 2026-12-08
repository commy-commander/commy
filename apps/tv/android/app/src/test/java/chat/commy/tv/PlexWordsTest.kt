package chat.commy.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import java.time.ZoneOffset

class PlexWordsTest {
    private val episode = PlexItem(
        key = "e1",
        title = "Pilot",
        name = "Pilot",
        kind = "episode",
        playable = true,
        durationMs = 3_000_000,
        offsetMs = 600_000,
        index = 1,
        season = 2,
        showTitle = "Paper Comets",
    )

    @Test
    fun episodeCardsShowPlaceAndTimeLeft() {
        assertEquals("S2 E1 · 40 min left", PlexLook.cardMeta(episode, true))
        assertEquals("Resume S2 E1 together", PlexLook.showWords(episode))
        assertEquals("Watch together", PlexLook.showWords(episode.copy(offsetMs = null, season = null)))
    }

    @Test
    fun showsCountAsSeenWhenEveryEpisodeIs() {
        val show = PlexItem(key = "s", title = "Show", name = "Show", kind = "show", episodes = 4, watchedEpisodes = 4, seasons = 1)
        assertTrue(PlexLook.seen(show))
        assertFalse(PlexLook.seen(show.copy(watchedEpisodes = 3)))
        assertEquals("Watched · 4 episodes", PlexLook.cardMeta(show, false))
    }

    @Test
    fun factsListTheUsefulBits() {
        val film = PlexItem(
            key = "f",
            title = "Film",
            name = "Film",
            kind = "movie",
            year = 2024,
            durationMs = 6_000_000,
            contentRating = "PG",
            rating = 7.5,
            resolution = "1080",
            genres = listOf("Drama", "Comedy", "Music"),
        )
        assertEquals(listOf("2024", "1 h 40 min", "PG", "\u2605 7.5", "1080p", "Drama, Comedy"), PlexLook.facts(film))
    }

    @Test
    fun creditsNameCastAndDirectors() {
        val film = PlexItem(
            key = "f",
            title = "Film",
            name = "Film",
            kind = "movie",
            directors = listOf("Dee"),
            cast = listOf(PlexPerson("A", null, null), PlexPerson("B", null, null), PlexPerson("C", null, null), PlexPerson("D", null, null)),
        )
        assertEquals("A, B, C · Directed by Dee", PlexLook.credits(film))
    }

    @Test
    fun endTimeReadsAsAClock() {
        assertEquals("10:30 AM", PlexLook.ends(30 * 60_000L, Instant.parse("2026-12-08T10:00:00Z"), ZoneOffset.UTC))
    }
}
