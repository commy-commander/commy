package chat.commy.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceTest {
    @Test
    fun peerQueueWaitsForEnoughSound() {
        val queue = PeerQueue()
        val out = FloatArray(480)
        queue.add(ShortArray(1_000) { 16_384 })
        queue.mixInto(out, out.size)
        assertEquals(0f, out[0])
        queue.add(ShortArray(PeerQueue.START_AFTER) { 16_384 })
        queue.mixInto(out, out.size)
        assertEquals(0.5f, out[0], 0.0001f)
        assertTrue(queue.playing)
    }

    @Test
    fun peerQueueDropsTheOldestWhenFull() {
        val queue = PeerQueue()
        repeat(10) { queue.add(ShortArray(PeerQueue.START_AFTER)) }
        assertEquals(PeerQueue.MOST_QUEUED, queue.queued)
    }

    @Test
    fun micFramerCutsFrames() {
        val frames = mutableListOf<ShortArray>()
        val framer = MicFramer(Speakers.RATE) { frames += it }
        framer.take(ShortArray(1_000) { 1 }, 1_000)
        assertEquals(2, frames.size)
        assertEquals(MicFramer.FRAME, frames[0].size)
    }

    @Test
    fun micFramerResamplesSlowMics() {
        val frames = mutableListOf<ShortArray>()
        val framer = MicFramer(16_000) { frames += it }
        framer.take(ShortArray(1_600) { 100 }, 1_600)
        assertEquals(10, frames.size)
    }
}
