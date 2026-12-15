package chat.commy.tv

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SoundsTest {
    private var now = 0L
    private val rules = ClickRules { now }

    @Test
    fun selectTicks() {
        assertTrue(rules.pressed())
        now += ClickRules.TICK_WAIT_MS
        assertTrue(rules.tickDue())
        assertFalse(rules.tickDue())
    }

    @Test
    fun aPanelRightAfterSelectReplacesTheTick() {
        rules.pressed()
        now += 100
        assertEquals(ClickRules.Sound.Open, rules.panel(true))
        assertFalse(rules.tickDue())
    }

    @Test
    fun aLatePanelKeepsTheTick() {
        rules.pressed()
        now += 200
        assertEquals(ClickRules.Sound.Close, rules.panel(false))
        assertTrue(rules.tickDue())
    }

    @Test
    fun quietOverVideoAndWhenTurnedOff() {
        rules.overVideo = true
        assertFalse(rules.pressed())
        assertNull(rules.panel(true))
        assertFalse(rules.moved())
        rules.overVideo = false
        rules.on = false
        assertFalse(rules.pressed())
        assertTrue(rules.moved())
    }

    @Test
    fun systemSoundsOffSilencesEverything() {
        rules.systemOn = false
        assertFalse(rules.pressed())
        assertFalse(rules.moved())
    }

    @Test
    fun theOutputStaysAwakeWhileTheAppIsShownAndInUse() {
        assertFalse(rules.keepsOutputAwake())
        rules.shown = true
        rules.keyed()
        now += ClickRules.AWAKE_AFTER_KEY_MS - 1
        assertTrue(rules.keepsOutputAwake())
        now += 1
        assertFalse(rules.keepsOutputAwake())
        rules.keyed()
        assertTrue(rules.keepsOutputAwake())
        rules.shown = false
        assertFalse(rules.keepsOutputAwake())
    }

    @Test
    fun systemSoundsOffLetsTheOutputSleep() {
        rules.shown = true
        rules.keyed()
        rules.systemOn = false
        assertFalse(rules.keepsOutputAwake())
    }
}
