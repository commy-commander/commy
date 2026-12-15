package chat.commy.tv

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.media.SoundPool
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.view.KeyEvent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

class ClickRules(private val clock: () -> Long) {
    enum class Sound { Tick, Open, Close }

    var on = true
    var overVideo = false
    var systemOn = true
    var shown = false
    private var pressedAt = Long.MIN_VALUE / 2
    private var keyedAt = Long.MIN_VALUE / 2
    private var tickPending = false

    private val allowed: Boolean get() = on && systemOn && !overVideo

    fun pressed(): Boolean {
        pressedAt = clock()
        tickPending = allowed
        return tickPending
    }

    fun tickDue(): Boolean {
        val due = tickPending
        tickPending = false
        return due && allowed
    }

    fun panel(opened: Boolean): Sound? {
        if (!allowed) return null
        if (clock() - pressedAt <= PAIRED_MS) tickPending = false
        return if (opened) Sound.Open else Sound.Close
    }

    fun moved(): Boolean = systemOn && !overVideo

    fun keyed() {
        keyedAt = clock()
    }

    fun keepsOutputAwake(): Boolean = shown && systemOn && clock() - keyedAt < AWAKE_AFTER_KEY_MS

    companion object {
        const val PAIRED_MS = 150L
        const val TICK_WAIT_MS = 90L
        const val AWAKE_AFTER_KEY_MS = 10 * 60 * 1000L
    }
}

private val sonification: AudioAttributes = AudioAttributes.Builder()
    .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
    .build()

class SilentTrack {
    private var track: AudioTrack? = null

    val running: Boolean get() = track != null

    fun start() {
        if (track == null) track = runCatching { looping().also { it.play() } }.getOrNull()
    }

    fun stop() {
        track?.let {
            runCatching { it.stop() }
            it.release()
        }
        track = null
    }

    private fun looping(): AudioTrack {
        val frames = RATE / 2
        val made = AudioTrack.Builder()
            .setAudioAttributes(sonification)
            .setAudioFormat(
                AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(RATE)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .build(),
            )
            .setTransferMode(AudioTrack.MODE_STATIC)
            .setBufferSizeInBytes(frames * 2)
            .build()
        made.write(ShortArray(frames), 0, frames)
        made.setLoopPoints(0, frames, -1)
        return made
    }

    private companion object {
        const val RATE = 48_000
    }
}

class Sounds(private val context: Context) {
    private val pool = SoundPool.Builder()
        .setMaxStreams(3)
        .setAudioAttributes(sonification)
        .build()
    private val tick = pool.load(context, R.raw.click_select, 1)
    private val open = pool.load(context, R.raw.click_open, 1)
    private val close = pool.load(context, R.raw.click_close, 1)
    private val audio = context.getSystemService(AudioManager::class.java)
    private val prefs = context.getSharedPreferences("chat.commy.tv.settings", Context.MODE_PRIVATE)
    private val main = Handler(Looper.getMainLooper())
    private val rules = ClickRules(SystemClock::uptimeMillis)
    private val silence = SilentTrack()
    private val settle = Runnable { keepOutputAwake() }

    var clicksOn by mutableStateOf(prefs.getBoolean(KEY, true))
        private set

    init {
        rules.on = clicksOn
    }

    fun setClicks(on: Boolean) {
        clicksOn = on
        rules.on = on
        prefs.edit().putBoolean(KEY, on).apply()
    }

    fun overVideo(on: Boolean) {
        rules.overVideo = on
    }

    private fun refreshSystem() {
        rules.systemOn = Settings.System.getInt(context.contentResolver, Settings.System.SOUND_EFFECTS_ENABLED, 1) != 0
    }

    fun shown(on: Boolean) {
        rules.shown = on
        refreshSystem()
        if (on) rules.keyed()
        keepOutputAwake()
    }

    private fun keepOutputAwake() {
        main.removeCallbacks(settle)
        if (rules.keepsOutputAwake()) {
            silence.start()
            main.postDelayed(settle, ClickRules.AWAKE_AFTER_KEY_MS)
        } else {
            silence.stop()
        }
    }

    fun key(event: KeyEvent) {
        if (event.action != KeyEvent.ACTION_DOWN) return
        refreshSystem()
        rules.keyed()
        if (!silence.running) keepOutputAwake()
        if (event.repeatCount > 0) return
        when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_BUTTON_A -> {
                if (rules.pressed()) main.postDelayed({ if (rules.tickDue()) play(tick, 1f) }, ClickRules.TICK_WAIT_MS)
            }
            KeyEvent.KEYCODE_DPAD_UP -> move(AudioManager.FX_FOCUS_NAVIGATION_UP)
            KeyEvent.KEYCODE_DPAD_DOWN -> move(AudioManager.FX_FOCUS_NAVIGATION_DOWN)
            KeyEvent.KEYCODE_DPAD_LEFT -> move(AudioManager.FX_FOCUS_NAVIGATION_LEFT)
            KeyEvent.KEYCODE_DPAD_RIGHT -> move(AudioManager.FX_FOCUS_NAVIGATION_RIGHT)
        }
    }

    private fun move(effect: Int) {
        if (rules.moved()) audio.playSoundEffect(effect)
    }

    fun panel(opened: Boolean) {
        refreshSystem()
        when (rules.panel(opened)) {
            ClickRules.Sound.Open -> play(open, 1f)
            ClickRules.Sound.Close -> play(close, 1f)
            else -> Unit
        }
    }

    private fun play(sound: Int, volume: Float) {
        pool.play(sound, volume, volume, 1, 0, 1f)
    }

    private companion object {
        const val KEY = "click-sounds"
    }
}
