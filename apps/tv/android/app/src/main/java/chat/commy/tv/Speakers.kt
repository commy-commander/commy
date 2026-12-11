package chat.commy.tv

import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.NoiseSuppressor
import android.util.Log

class PeerQueue {
    private var samples = ShortArray(0)
    private var head = 0
    private var tail = 0
    var playing = false
        private set

    val queued: Int get() = tail - head

    fun add(pcm: ShortArray) {
        if (tail + pcm.size > samples.size) {
            val kept = tail - head
            val grown = ShortArray(maxOf(samples.size, kept + pcm.size, START_AFTER * 2))
            System.arraycopy(samples, head, grown, 0, kept)
            samples = grown
            head = 0
            tail = kept
        }
        System.arraycopy(pcm, 0, samples, tail, pcm.size)
        tail += pcm.size
        if (queued > MOST_QUEUED) head += queued - MOST_QUEUED
    }

    fun mixInto(out: FloatArray, count: Int) {
        if (!playing && queued < START_AFTER) return
        playing = true
        for (i in 0 until count) {
            if (head >= tail) {
                playing = false
                return
            }
            out[i] += samples[head] / 32768f
            head += 1
        }
    }

    companion object {
        const val START_AFTER = 2_880
        const val MOST_QUEUED = 14_400
    }
}

class MicFramer(private val rate: Int, private val send: (ShortArray) -> Unit) {
    private val pending = ShortArray(FRAME * 4)
    private var filled = 0
    private var phase = 0.0
    private var last: Short = 0

    fun take(input: ShortArray, count: Int) {
        if (rate == Speakers.RATE) {
            for (i in 0 until count) push(input[i])
            return
        }
        val step = rate.toDouble() / Speakers.RATE
        var at = phase
        while (at < count) {
            val low = at.toInt()
            val before = if (low == 0) last else input[low - 1]
            val after = input[low]
            val frac = at - low
            push((before + (after - before) * frac).toInt().toShort())
            at += step
        }
        phase = at - count
        if (count > 0) last = input[count - 1]
    }

    private fun push(sample: Short) {
        pending[filled] = sample
        filled += 1
        if (filled == FRAME) {
            send(pending.copyOf(FRAME))
            filled = 0
        }
    }

    companion object {
        const val FRAME = 480
    }
}

object MicKinds {
    private val plugged = setOf(
        AudioDeviceInfo.TYPE_USB_DEVICE,
        AudioDeviceInfo.TYPE_USB_HEADSET,
        AudioDeviceInfo.TYPE_WIRED_HEADSET,
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
        AudioDeviceInfo.TYPE_BLE_HEADSET,
    )

    fun real(type: Int, hasBuiltInMic: Boolean): Boolean =
        type in plugged || (type == AudioDeviceInfo.TYPE_BUILTIN_MIC && hasBuiltInMic)
}

class Speakers(private val context: Context) {
    private val log = "commy.voice"
    private val audio = context.getSystemService(AudioManager::class.java)
    private val queues = HashMap<String, PeerQueue>()
    private val lock = Object()
    @Volatile private var hushed = false
    @Volatile private var running = false
    private var player: Thread? = null
    private var track: AudioTrack? = null
    @Volatile private var talking = false
    private var recorder: Thread? = null
    @Volatile private var micSend: ((ShortArray) -> Unit)? = null
    var micLost: (() -> Unit)? = null

    val micOn: Boolean get() = micSend != null

    private val hasBuiltInMic = context.packageManager.hasSystemFeature(PackageManager.FEATURE_MICROPHONE)

    private fun microphones(): List<AudioDeviceInfo> =
        audio.getDevices(AudioManager.GET_DEVICES_INPUTS).filter { MicKinds.real(it.type, hasBuiltInMic) }

    val micShowing: Boolean get() = microphones().isNotEmpty()

    val micName: String? get() = microphones().firstOrNull()?.productName?.toString()?.takeIf { it.isNotBlank() }

    fun hush(on: Boolean) {
        hushed = on
        if (on) synchronized(lock) { queues.clear() }
    }

    fun start() {
        if (running) return
        running = true
        val made = makeTrack(talking)
        track = made
        made.play()
        player = Thread({ pump(made) }, "commy-speakers").apply {
            priority = Thread.MAX_PRIORITY
            start()
        }
        Log.i(log, "speakers on")
    }

    private fun makeTrack(voiceChat: Boolean): AudioTrack {
        val usage = if (voiceChat) AudioAttributes.USAGE_VOICE_COMMUNICATION else AudioAttributes.USAGE_MEDIA
        val format = AudioFormat.Builder()
            .setSampleRate(RATE)
            .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .build()
        val least = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_FLOAT)
        return AudioTrack.Builder()
            .setAudioAttributes(AudioAttributes.Builder().setUsage(usage).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            .setAudioFormat(format)
            .setBufferSizeInBytes(maxOf(least, STEP * 4 * 4))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
    }

    private fun pump(out: AudioTrack) {
        val mix = FloatArray(STEP)
        while (running && track === out) {
            mix.fill(0f)
            synchronized(lock) {
                for (queue in queues.values) queue.mixInto(mix, STEP)
            }
            for (i in mix.indices) mix[i] = mix[i].coerceIn(-1f, 1f)
            if (out.write(mix, 0, STEP, AudioTrack.WRITE_BLOCKING) < 0) break
        }
        runCatching { out.stop() }
        out.release()
    }

    fun stop() {
        synchronized(lock) { queues.clear() }
        if (micOn) return
        halt()
    }

    private fun halt() {
        running = false
        track = null
        player?.join(500)
        player = null
    }

    private fun restartTrack() {
        if (!running) return
        halt()
        start()
    }

    fun play(peer: String, pcm: ShortArray) {
        if (hushed) return
        if (!running) start()
        synchronized(lock) {
            val known = queues.containsKey(peer)
            queues.getOrPut(peer) { PeerQueue() }.add(pcm)
            if (!known) Log.i(log, "voice from $peer started")
        }
    }

    @SuppressLint("MissingPermission")
    fun startMic(send: (ShortArray) -> Unit): Boolean {
        if (!micShowing) return false
        val rate = listOf(RATE, 44_100, 16_000).firstOrNull {
            AudioRecord.getMinBufferSize(it, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT) > 0
        } ?: return false
        val least = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val record = runCatching {
            AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(least, rate / 10 * 2))
        }.getOrNull() ?: return false
        if (record.state != AudioRecord.STATE_INITIALIZED) {
            record.release()
            return false
        }
        val echo = if (AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(record.audioSessionId)?.apply { enabled = true } else null
        val noise = if (NoiseSuppressor.isAvailable()) NoiseSuppressor.create(record.audioSessionId)?.apply { enabled = true } else null
        micSend = send
        talking = true
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        restartTrack()
        runCatching { record.startRecording() }.onFailure {
            echo?.release()
            noise?.release()
            record.release()
            endMic()
            return false
        }
        val framer = MicFramer(rate) { frame -> micSend?.invoke(frame) }
        recorder = Thread({
            val buffer = ShortArray(rate / 100)
            while (micSend != null) {
                val got = record.read(buffer, 0, buffer.size)
                if (got < 0) {
                    Log.i(log, "the microphone went away")
                    endMic()
                    micLost?.invoke()
                    break
                }
                framer.take(buffer, got)
            }
            runCatching { record.stop() }
            echo?.release()
            noise?.release()
            record.release()
        }, "commy-mic").apply { start() }
        Log.i(log, "mic on, $rate Hz, echo removal ${echo != null}")
        return true
    }

    fun stopMic() {
        endMic()
        recorder?.join(500)
        recorder = null
    }

    private fun endMic() {
        if (micSend == null) return
        micSend = null
        talking = false
        audio.mode = AudioManager.MODE_NORMAL
        restartTrack()
        Log.i(log, "mic off")
    }

    companion object {
        const val RATE = 48_000
        const val STEP = 480
    }
}
