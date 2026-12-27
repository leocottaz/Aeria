package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Test

class PhoneBatteryTest {
    @Test
    fun paliers() {
        var was = 0
        fun at(level: Int, plugged: Boolean = false): Int { was = PhoneBattery.step(level, plugged, was); return was }
        assertEquals(0, at(21))
        assertEquals(20, at(20))
        assertEquals("le niveau hésite", 20, at(21))
        assertEquals(20, at(11))
        assertEquals(10, at(10))
        assertEquals(10, at(11))
        assertEquals("en charge", 0, at(9, plugged = true))
        assertEquals("débranché trop tôt", 10, at(10))
        assertEquals(0, at(80))
        assertEquals("niveau inconnu", 0, at(-1))
    }
}
