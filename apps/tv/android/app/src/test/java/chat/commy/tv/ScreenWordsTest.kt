package chat.commy.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import java.time.ZoneOffset

class ScreenWordsTest {
    private val text = ChannelInfo("t1", "general", "text", position = 2)
    private val voice = ChannelInfo("v1", "Lounge", "voice", voiceUsers = listOf("Ana", "Bo"), voiceUserIds = listOf("a", "b"), voiceMuted = listOf(false, true), parent = "c1")
    private val category = ChannelInfo("c1", "Hangout", "category", position = 1)
    private val hidden = ChannelInfo("h1", "secret", "text", canView = false)
    private val server = ServerInfo(
        "s1",
        "Comet Club",
        null,
        emptyList(),
        listOf(voice, text, category, hidden),
        listOf(
            MemberInfo("a", "ana", presence = "online"),
            MemberInfo("b", "Bo", presence = "offline"),
            MemberInfo("c", "Cy", presence = "idle"),
            MemberInfo("d", "Di", presence = "offline", customStatus = "Out"),
        ),
        listOf(ScreenShareInfo("a", "Ana", "v1")),
        emptyList(),
    )

    @Test
    fun groupsPutLooseChannelsFirstAndHideUnseenOnes() {
        val groups = server.groups
        assertEquals(listOf("", "Hangout"), groups.map { it.name })
        assertEquals(listOf("t1"), groups[0].channels.map { it.id })
        assertEquals(listOf("v1"), groups[1].channels.map { it.id })
    }

    @Test
    fun channelCounts() {
        assertEquals("You're here", ChannelWords.count(voice, null, true))
        assertEquals("2 here", ChannelWords.count(voice, null, false))
        val run = WatchRun("r", WatchSource.Youtube("x"), "a", true)
        assertEquals("2 listening", ChannelWords.count(voice, run, false))
        assertEquals("headphones", ChannelWords.glyph(voice, run))
        assertEquals("hash", ChannelWords.glyph(text, null))
        assertEquals("speaker", ChannelWords.glyph(voice, null))
    }

    @Test
    fun membersSplitIntoVoiceOnlineAndOffline() {
        val rooms = MemberParts.rooms(server)
        val parts = MemberParts.parts(server, rooms)
        assertEquals(listOf("In voice", "Online", "Offline"), parts.map { it.title })
        assertEquals(listOf("ana", "Bo"), parts[0].people.map { it.name })
        assertEquals(listOf("Cy"), parts[1].people.map { it.name })
        assertEquals("In Lounge", MemberParts.words(server.members[0], rooms, emptySet()))
        assertEquals("Blocked", MemberParts.words(server.members[0], rooms, setOf("a")))
        assertEquals("Away", MemberParts.words(server.members[2], rooms, emptySet()))
        assertEquals("Out", MemberParts.words(server.members[3], rooms, emptySet()))
    }

    @Test
    fun roomWordsFollowTheMic() {
        assertEquals("You're listening. Your mic is off.", RoomWords.status(false, null, true))
        assertEquals("People can hear you through Headset.", RoomWords.status(false, "Headset", false))
        assertEquals("This TV is the screen. Your voice is on your phone or computer.", RoomWords.status(true, "Headset", false))
        assertEquals("Talk from your phone" to "phone", RoomWords.talkKey(null, true, false))
        assertEquals("Talk on this TV" to "mic", RoomWords.talkKey(null, true, true))
        assertEquals("Unmute" to "micOff", RoomWords.talkKey("Headset", true, true))
    }

    @Test
    fun peopleInTheRoomSayWhereTheyAre() {
        assertEquals("On Google TV", RoomWords.person("me", "me", true, false, false, false, false, false))
        assertEquals("Voice elsewhere · Google TV screen", RoomWords.person("me", "me", true, true, true, false, false, false))
        assertEquals("On your phone or computer", RoomWords.person("me", "me", false, true, false, false, false, false))
        assertEquals("Talking", RoomWords.person("a", "me", true, false, false, true, true, true))
        assertEquals("Sharing a screen", RoomWords.person("a", "me", true, false, false, false, true, true))
        assertEquals("Mic off", RoomWords.person("b", "me", true, false, false, false, false, true))
    }

    @Test
    fun safetyMenuOffersMessageOnlyWhenAllowed() {
        val person = ReportTarget("u", "Ana", ReportTarget.Place.Server, canMessage = true)
        assertEquals(listOf("Message Ana", "Report Ana", "Block Ana"), SafetyChoices.menu(person, false).map { it.label })
        assertEquals(listOf("Report Ana", "Unblock Ana"), SafetyChoices.menu(person, true).map { it.label })
        val message = person.copy(messageId = "m", canMessage = false)
        assertEquals(listOf("Report message", "Block Ana"), SafetyChoices.menu(message, false).map { it.label })
    }

    @Test
    fun reportRepliesNameWhoGotIt() {
        assertEquals("Report sent to Commy. Contact them at abuse@x.test.", ReportSent.words("""{"host":{"operator":"Commy","contact":"abuse@x.test"}}"""))
        assertEquals("Report sent", ReportSent.words("{}"))
        assertEquals(setOf("a", "b"), SafetyView.blocked("""{"blocked":[{"id":"a"},{"id":"b"}]}"""))
    }

    @Test
    fun theaterClockAndStatus() {
        assertEquals("0:05", TheaterWords.clock(5.4))
        assertEquals("1:02:03", TheaterWords.clock(3723.0))
        assertEquals("0:00", TheaterWords.clock(-3.0))
        val room = WatchRoom(WatchRun("r", WatchSource.Link("https://x.test/a.mp4"), "a", false))
        assertEquals("Watch together", TheaterWords.status(room, false))
        room.playback = Playback(false, 3.0, 10.0)
        assertEquals("Paused", TheaterWords.status(room, true))
        room.playback = Playback(false, 0.0, -1.0)
        assertEquals("Waiting for someone's picture to catch up", TheaterWords.status(room, true))
    }

    @Test
    fun streamWaitingWords() {
        val watch = Watch(Feed.Screen, "a", "Ana")
        assertEquals("Waiting for Ana's screen", StreamWords.waiting(watch, false))
        assertEquals("Ana's screen isn't sending a picture yet.", StreamWords.waiting(watch, true))
    }

    @Test
    fun expressionsSplitIntoPieces() {
        val pieces = ExpressionText.pieces("hi <:wave:ab@cd> there")
        assertEquals(3, pieces.size)
        assertEquals(ExpressionText.Piece.Emoji("wave", "ab@cd"), pieces[1])
        assertTrue(ExpressionText.onlyEmoji(ExpressionText.pieces(" <:wave:ab@cd> ")))
        assertEquals(ExpressionText.Token("cat", "ab@cd"), ExpressionText.sticker("<sticker:cat:ab@cd>"))
        assertNull(ExpressionText.emoji("x <:wave:ab@cd>"))
    }

    @Test
    fun namesLoseTheirLeadingEmoji() {
        val emojis = listOf(EmojiInfo("star", "pic@1"))
        assertEquals(NameLead.Parts("pic@1", "lobby"), NameLead.of(":star:-lobby", emojis))
        assertNull(NameLead.of(":moon: lobby", emojis))
        assertNull(NameLead.of("lobby", emojis))
    }

    @Test
    fun sentTimesReadPlainly() {
        assertEquals("Dec 7, 9:10 AM", SentAt.words(Instant.parse("2026-12-07T09:10:00Z"), ZoneOffset.UTC))
    }
}
