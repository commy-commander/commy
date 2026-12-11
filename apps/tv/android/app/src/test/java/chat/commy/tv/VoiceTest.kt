package chat.commy.tv

import android.media.AudioDeviceInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceTest {
    @Test
    fun aBoxWithoutAMicOnlyTalksThroughAPluggedInOne() {
        assertFalse(MicKinds.real(AudioDeviceInfo.TYPE_BUILTIN_MIC, hasBuiltInMic = false))
        assertTrue(MicKinds.real(AudioDeviceInfo.TYPE_BUILTIN_MIC, hasBuiltInMic = true))
        assertTrue(MicKinds.real(AudioDeviceInfo.TYPE_USB_HEADSET, hasBuiltInMic = false))
        assertFalse(MicKinds.real(AudioDeviceInfo.TYPE_REMOTE_SUBMIX, hasBuiltInMic = false))
        assertFalse(MicKinds.real(AudioDeviceInfo.TYPE_TV_TUNER, hasBuiltInMic = true))
    }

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
