package chat.commy.tv

import android.net.Uri
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.ExoPlaybackException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PlaybackWordsTest {
    private fun rendererFailure(format: Format, code: Int = PlaybackException.ERROR_CODE_DECODER_INIT_FAILED) =
        ExoPlaybackException.createForRenderer(RuntimeException("decoder"), "MediaCodecVideoRenderer", 0, format, C.FORMAT_UNSUPPORTED_SUBTYPE, false, code)

    private fun httpFailure(status: Int) = PlaybackException(
        "http",
        HttpDataSource.InvalidResponseCodeException(status, null, null, emptyMap(), DataSpec(Uri.parse("https://plex.example/start.m3u8")), ByteArray(0)),
        PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS,
    )

    @Test
    fun aVideoTheTvCannotDecodeSaysWhatItIsAndOffersALowerQuality() {
        val hevc = Format.Builder().setSampleMimeType(MimeTypes.VIDEO_H265).setWidth(3840).setHeight(2160).build()
        val trouble = PlaybackWords.plex(rendererFailure(hevc), "Original")
        assertEquals("This TV can't play this title's video as Plex sent it. Try 720p, which asks Plex to convert it for this TV.", trouble.words)
        assertEquals("Video: HEVC · 3840×2160", trouble.detail)
        assertTrue(trouble.lowerHelps)
    }

    @Test
    fun soundTheTvCannotPlayIsNamed() {
        val truehd = Format.Builder().setSampleMimeType(MimeTypes.AUDIO_TRUEHD).setChannelCount(8).build()
        val trouble = PlaybackWords.plex(rendererFailure(truehd), "720p")
        assertEquals("This TV can't play this title's sound as Plex sent it. Pick another title, or watch this one in the Plex app.", trouble.words)
        assertEquals("Sound: Dolby TrueHD · 8 channels", trouble.detail)
        assertFalse(trouble.lowerHelps)
    }

    @Test
    fun dolbyVisionPointsToThePlexApp() {
        val vision = Format.Builder().setSampleMimeType(MimeTypes.VIDEO_DOLBY_VISION).setWidth(3840).setHeight(2160).build()
        val trouble = PlaybackWords.plex(rendererFailure(vision), "Original")
        assertEquals(PlaybackWords.PLEX_DOLBY_VISION, trouble.words)
        assertFalse(trouble.lowerHelps)
    }

    @Test
    fun theServerTurningTheStreamDownSaysSo() {
        assertEquals(PlaybackWords.PLEX_REFUSED, PlaybackWords.plex(httpFailure(403), "Original").words)
        assertEquals("Plex answered 403", PlaybackWords.plex(httpFailure(403), "Original").detail)
        assertEquals(PlaybackWords.PLEX_MISSING, PlaybackWords.plex(httpFailure(404), "Original").words)
        assertEquals(PlaybackWords.PLEX_SIGNED_OUT, PlaybackWords.plex(httpFailure(401), "Original").words)
    }

    @Test
    fun anUnreachableServerSaysSoWithTheCode() {
        val trouble = PlaybackWords.plex(PlaybackException("down", null, PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED), "Original")
        assertEquals(PlaybackWords.PLEX_UNREACHABLE, trouble.words)
        assertEquals("Code IO_NETWORK_CONNECTION_FAILED", trouble.detail)
    }
}
