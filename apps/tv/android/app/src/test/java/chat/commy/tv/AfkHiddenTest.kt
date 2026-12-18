package chat.commy.tv

import org.junit.Assert.assertEquals
import org.junit.Test

class AfkHiddenTest {
    private val text = ChannelInfo("t1", "general", "text", position = 1)
    private val lounge = ChannelInfo("v1", "Lounge", "voice", voiceUsers = listOf("Ana"), voiceUserIds = listOf("a"), voiceMuted = listOf(false), position = 2)
    private val afk = ChannelInfo("v2", "AFK", "voice", voiceUsers = listOf("Bo"), voiceUserIds = listOf("b"), voiceMuted = listOf(false), position = 3)
    private val server = ServerInfo("s1", "Comet Club", null, emptyList(), listOf(text, lounge, afk), emptyList(), emptyList(), emptyList(), afkChannel = "v2")

    @Test
    fun theAfkRoomIsNotListedAsARoomToJoin() {
        assertEquals(listOf("t1", "v1"), server.groups.flatMap { it.channels }.map { it.id })
    }

    @Test
    fun peopleParkedInAfkAreNotShownAsLive() {
        assertEquals(listOf("v1"), server.live(ServerRow("s1", "Comet Club", 2, null)).map { it.channel.id })
    }
}
