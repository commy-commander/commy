package chat.commy.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class WatchTogetherTest {
    private fun json(text: String) = Json.parse(text)!!

    private val run = WatchRun("run1", WatchSource.Link("https://example.com/films/Night_Sky.mp4"), "starter", false)

    @Test
    fun linkTitlesDropTheEnding() {
        assertEquals("Night Sky", run.title)
        assertEquals("clip.mkv", WatchSource.tidy("clip.mkv"))
        assertEquals("YouTube video", WatchSource.Youtube("abc").title(false))
        assertEquals("Song", WatchSource.Plex("1", "2", "").title(true))
    }

    @Test
    fun aTvWhoseClockRunsFastPlaysInStepOnceItReadsTheServiceClock() {
        val tvFastBy = 1_400.0
        val resumed = Playback(true, 600.0, 1_000_000.0)
        val phoneNow = 1_005_000.0
        val tvOwnClock = phoneNow + tvFastBy
        assertTrue(Playback.needsSeek(resumed.target(phoneNow), resumed.target(tvOwnClock)))
        val clock = SharedClock()
        clock.heard(json("""{"offset":-1400}"""))
        assertEquals(resumed.target(phoneNow), resumed.target(clock.now(tvOwnClock)), 0.0001)
    }

    @Test
    fun aMissingOrAbsurdServiceClockLeavesTheTvClockInCharge() {
        val clock = SharedClock()
        clock.heard(json("""{"offset":-900}"""))
        assertEquals(9_100.0, clock.now(10_000.0), 0.0001)
        for (answer in listOf("""{"offset":null}""", """{}""", """{"offset":660000}""", """{"offset":-660000}""")) {
            clock.heard(json(answer))
            assertEquals(10_000.0, clock.now(10_000.0), 0.0001)
        }
        clock.heard(null)
        assertEquals(0.0, clock.offsetMs, 0.0)
    }

    @Test
    fun plexMediaWinsOverActivity() {
        val media = json("""{"id":"m1","starter":"u1","listen":false,"media":{"provider":"plex","library":"lib","item":"42","title":"Film"}}""")
        val found = WatchRun.of(null, media)!!
        assertEquals(WatchSource.Plex("lib", "42", "Film"), found.source)
        assertEquals("Film", found.title)
    }

    @Test
    fun activityGivesAListenRun() {
        val activity = json("""{"id":"a1","starter":"u2","more":"listen","kind":{"watch":{"source":{"link":{"url":"https://x.test/song.mp3"}}}}}""")
        val found = WatchRun.of(activity, null)!!
        assertTrue(found.listen)
        assertEquals("song", found.title)
    }

    @Test
    fun triviaIsNotAWatch() {
        val activity = json("""{"id":"a1","starter":"u2","more":{"trivia":{}},"kind":{"watch":{"source":{"link":{"url":"https://x.test/a.mp4"}}}}}""")
        assertNull(WatchRun.of(activity, null))
    }

    @Test
    fun playbackMovesWithTheClock() {
        val playing = Playback(true, 10.0, 1_000.0)
        assertEquals(12.0, playing.target(3_000.0), 0.0001)
        assertEquals(10.0, Playback(false, 10.0, 1_000.0).target(3_000.0), 0.0001)
        assertTrue(Playback(false, 0.0, -1.0).held)
        assertTrue(Playback.needsSeek(10.0, 11.5))
        assertFalse(Playback.needsSeek(10.0, 10.5))
    }

    @Test
    fun badPlaybackIsRefused() {
        assertNull(Playback.of(json("""{"position":-3}""")))
        assertNull(Playback.of(json("""{"playing":true}""")))
        assertEquals(Playback(true, 5.0, null), Playback.of(json("""{"playing":true,"position":5,"at":0}""")))
    }

    @Test
    fun plainTitlesLoseControlsAndStayShort() {
        assertEquals("a b", QueuedWatch.plain("  a\u0007b \t"))
        assertEquals(QueuedWatch.TITLE_MOST, QueuedWatch.plain("x".repeat(300)).length)
    }

    @Test
    fun joinedPeopleMayAddAndStarterMayRemove() {
        val room = WatchRoom(run)
        assertEquals(WatchRoom.Heard.People, room.hear(json("\"join\""), "friend", 1.0))
        val add = json("""{"add":{"source":{"link":{"url":"https://x.test/next.mp4"}},"title":"Next"}}""")
        assertEquals(WatchRoom.Kept.Lineup, room.keep(add, "friend"))
        assertEquals(WatchRoom.Kept.Nothing, room.keep(add, "stranger"))
        assertEquals("Next", room.queue.single().label(false))
        assertEquals(WatchRoom.Kept.Nothing, room.keep(json("""{"remove":{"slot":1}}"""), "someone"))
        assertEquals(WatchRoom.Kept.Lineup, room.keep(json("""{"remove":{"slot":1}}"""), "starter"))
        assertTrue(room.queue.isEmpty())
    }

    @Test
    fun filesCannotBeQueued() {
        val room = WatchRoom(run)
        val add = json("""{"add":{"source":{"attachment":{"attachment":{"filename":"a.mp4"}}}}}""")
        assertEquals(WatchRoom.Kept.Nothing, room.keep(add, "starter"))
    }

    @Test
    fun staleInputIsIgnored() {
        val room = WatchRoom(run)
        room.hear(json("\"join\""), "friend", 5.0)
        assertEquals(WatchRoom.Heard.Ignored, room.hear(json("\"leave\""), "friend", 4.0))
        assertTrue(room.watches("friend"))
    }

    @Test
    fun playFromSomeoneWhoseJoinWasMissedCountsAsTheirJoin() {
        val room = WatchRoom(run)
        val play = json("""{"playback":{"playing":true,"position":310,"at":1000}}""")
        assertEquals(WatchRoom.Heard.LateJoiner, room.hear(play, "friend", 1.0))
        assertTrue(room.watches("friend"))
        assertTrue(room.playback.playing)
        assertEquals(WatchRoom.Heard.PlaybackChanged, room.hear(json("""{"playback":{"playing":false,"position":312,"at":3000}}"""), "friend", 2.0))
        assertEquals(false, room.playback.playing)
    }

    @Test
    fun onlyTheStarterSetsTheLineup() {
        val room = WatchRoom(run)
        val lineup = json("""{"queue":{"lineup":{"items":[{"slot":7,"by":"starter","source":{"link":{"url":"https://x.test/b.mp4"}},"title":"B"}]}}}""")
        assertEquals(WatchRoom.Heard.Ignored, room.hear(lineup, "friend", null))
        assertEquals(WatchRoom.Heard.Lineup, room.hear(lineup, "starter", null))
        assertEquals(7, room.queue.single().slot)
    }

    @Test
    fun skipNeedsTheStarterAndAQueue() {
        val room = WatchRoom(run)
        val skip = json("""{"skip":{"run":"run1"}}""")
        assertEquals(WatchRoom.Kept.Nothing, room.keep(skip, "starter"))
        room.keep(json("""{"add":{"source":{"link":{"url":"https://x.test/c.mp4"}}}}"""), "starter")
        assertTrue(room.maySkip("starter"))
        assertFalse(room.maySkip("friend"))
        assertEquals(WatchRoom.Kept.Advance, room.keep(skip, "starter"))
    }

    @Test
    fun carryingMovesTheQueueOn() {
        val room = WatchRoom(run)
        room.keep(json("""{"add":{"source":{"link":{"url":"https://x.test/c.mp4"}}}}"""), "starter")
        val next = WatchRun("run2", WatchSource.Link("https://x.test/c.mp4"), "starter", false)
        assertTrue(room.continues(next))
        val carried = room.carried(next)
        assertTrue(carried.queue.isEmpty())
        assertEquals("starter", carried.playingBy)
    }

    @Test
    fun aRoomHandedToAnHeirKeepsItsPlaceQueueAndWatchers() {
        val room = WatchRoom(run)
        room.hear(json("\"join\""), "friend", 1.0)
        room.hear(json("\"join\""), "heir", 1.0)
        room.hear(json("""{"playback":{"playing":true,"position":310,"at":1000}}"""), "starter", 2.0)
        room.keep(json("""{"add":{"source":{"link":{"url":"https://x.test/c.mp4"}}}}"""), "friend")
        val handed = room.handedTo(run.copy(starter = "heir"))
        assertEquals(listOf("heir", "friend"), handed.participants)
        assertEquals(room.playback, handed.playback)
        assertEquals(1, handed.queue.size)
        assertTrue(handed.maySkip("heir"))
        assertFalse(handed.maySkip("starter"))
        assertEquals(WatchRoom.Heard.Ignored, handed.hear(json("""{"sync":{"participants":[],"playing":false,"position":0,"at":1}}"""), "starter", 3.0))
        assertEquals(WatchRoom.Heard.Ignored, handed.hear(json("\"join\""), "friend", 1.0))
    }
}
