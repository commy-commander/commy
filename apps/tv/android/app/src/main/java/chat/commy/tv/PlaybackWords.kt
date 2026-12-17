package chat.commy.tv

import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.ExoPlaybackException

data class PlaybackTrouble(val words: String, val detail: String? = null, val lowerHelps: Boolean = false)

object PlaybackWords {
    const val PLEX_FAILED = "Plex couldn't play this title. Some Dolby Vision movies only play in the Plex app."
    const val PLEX_SIGNED_OUT = "Your Plex sign-in has expired. Sign in with Plex again."
    const val PLEX_DOLBY_VISION = "This movie uses a Dolby Vision format that Plex can't convert for Commy yet. Play it in the Plex app for now."
    const val PLEX_REFUSED = "The Plex server is at its stream limit. Stop another stream or wait a minute, then start this again."
    const val PLEX_MISSING = "The Plex server no longer has this title. Pick it again from Plex."
    const val PLEX_UNREACHABLE = "Google TV couldn't reach the Plex server. Check that the server is on and that Remote Access is on in Plex if you're away from home."
    const val PLEX_SLOW = "The connection to the Plex server is too slow for this title. Pick a lower quality in More and start it again."
    const val LOWER_QUALITY = "720p"

    private val lowerable = listOf("Original", "1080p")

    private val decoding = setOf(
        PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
        PlaybackException.ERROR_CODE_DECODER_QUERY_FAILED,
        PlaybackException.ERROR_CODE_DECODING_FAILED,
        PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES,
        PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
        PlaybackException.ERROR_CODE_AUDIO_TRACK_INIT_FAILED,
        PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED,
        PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED,
        PlaybackException.ERROR_CODE_PARSING_MANIFEST_UNSUPPORTED,
    )

    private val unreachable = setOf(
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
        PlaybackException.ERROR_CODE_IO_CLEARTEXT_NOT_PERMITTED,
    )

    private val stalled = setOf(
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT,
        PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW,
        PlaybackException.ERROR_CODE_TIMEOUT,
    )

    fun plex(error: Throwable?, quality: String): PlaybackTrouble {
        val code = (error as? PlaybackException)?.errorCode
        val status = responseCode(error)
        val format = (error as? ExoPlaybackException)?.takeIf { it.type == ExoPlaybackException.TYPE_RENDERER }?.rendererFormat
        val detail = format?.let(::describe) ?: code?.let { "Code ${PlaybackException.getErrorCodeName(it).removePrefix("ERROR_CODE_")}" }
        return when {
            status == 401 -> PlaybackTrouble(PLEX_SIGNED_OUT, "Plex answered 401")
            status == 403 || status == 429 || status == 503 -> PlaybackTrouble(PLEX_REFUSED, "Plex answered $status")
            status == 404 -> PlaybackTrouble(PLEX_MISSING, "Plex answered 404")
            format?.sampleMimeType == MimeTypes.VIDEO_DOLBY_VISION -> PlaybackTrouble(PLEX_DOLBY_VISION, detail)
            code in decoding -> {
                val lower = quality in lowerable
                PlaybackTrouble(cantDecode(format, lower), detail, lowerHelps = lower)
            }
            code in unreachable -> PlaybackTrouble(PLEX_UNREACHABLE, detail)
            code in stalled -> PlaybackTrouble(PLEX_SLOW, detail)
            else -> PlaybackTrouble(PLEX_FAILED, detail)
        }
    }

    private fun cantDecode(format: Format?, lower: Boolean): String {
        val part = if (format != null && MimeTypes.isAudio(format.sampleMimeType)) "sound" else "video"
        val next = if (lower) "Try $LOWER_QUALITY, which asks Plex to convert it for this TV." else "Pick another title, or watch this one in the Plex app."
        return "This TV can't play this title's $part as Plex sent it. $next"
    }

    fun describe(format: Format): String {
        val mime = format.sampleMimeType ?: format.codecs ?: "unknown"
        val name = codecNames[mime] ?: mime.substringAfter('/')
        return if (MimeTypes.isAudio(mime)) {
            val channels = format.channelCount.takeIf { it != Format.NO_VALUE }?.let { " · $it channels" } ?: ""
            "Sound: $name$channels"
        } else {
            val size = if (format.width != Format.NO_VALUE && format.height != Format.NO_VALUE) " · ${format.width}×${format.height}" else ""
            val hdr = when (format.colorInfo?.colorTransfer) {
                C.COLOR_TRANSFER_ST2084 -> " · HDR10"
                C.COLOR_TRANSFER_HLG -> " · HLG"
                else -> ""
            }
            "Video: $name$size$hdr"
        }
    }

    private fun responseCode(error: Throwable?): Int? {
        var cause = error
        while (cause != null) {
            if (cause is HttpDataSource.InvalidResponseCodeException) return cause.responseCode
            cause = cause.cause
        }
        return null
    }

    private val codecNames = mapOf(
        MimeTypes.VIDEO_H264 to "H.264",
        MimeTypes.VIDEO_H265 to "HEVC",
        MimeTypes.VIDEO_DOLBY_VISION to "Dolby Vision",
        MimeTypes.VIDEO_AV1 to "AV1",
        MimeTypes.VIDEO_VP9 to "VP9",
        MimeTypes.VIDEO_MPEG2 to "MPEG-2",
        MimeTypes.VIDEO_VC1 to "VC-1",
        MimeTypes.AUDIO_AAC to "AAC",
        MimeTypes.AUDIO_AC3 to "Dolby Digital",
        MimeTypes.AUDIO_E_AC3 to "Dolby Digital Plus",
        MimeTypes.AUDIO_E_AC3_JOC to "Dolby Atmos",
        MimeTypes.AUDIO_TRUEHD to "Dolby TrueHD",
        MimeTypes.AUDIO_DTS to "DTS",
        MimeTypes.AUDIO_DTS_HD to "DTS-HD",
        MimeTypes.AUDIO_DTS_EXPRESS to "DTS Express",
        MimeTypes.AUDIO_FLAC to "FLAC",
        MimeTypes.AUDIO_OPUS to "Opus",
    )
}
