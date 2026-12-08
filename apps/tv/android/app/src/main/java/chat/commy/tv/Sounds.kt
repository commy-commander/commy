package chat.commy.tv

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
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
    private var pressedAt = Long.MIN_VALUE / 2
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

    companion object {
        const val PAIRED_MS = 150L
        const val TICK_WAIT_MS = 90L
    }
}

class Sounds(private val context: Context) {
    private val pool = SoundPool.Builder()
        .setMaxStreams(3)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build(),
        )
        .build()
    private val tick = pool.load(context, R.raw.click_select, 1)
    private val open = pool.load(context, R.raw.click_open, 1)
    private val close = pool.load(context, R.raw.click_close, 1)
    private val audio = context.getSystemService(AudioManager::class.java)
    private val prefs = context.getSharedPreferences("chat.commy.tv.settings", Context.MODE_PRIVATE)
    private val main = Handler(Looper.getMainLooper())
    private val rules = ClickRules(SystemClock::uptimeMillis)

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

    fun key(event: KeyEvent) {
        if (event.action != KeyEvent.ACTION_DOWN || event.repeatCount > 0) return
        refreshSystem()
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
