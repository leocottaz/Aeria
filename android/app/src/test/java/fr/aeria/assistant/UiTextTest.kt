package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Test

class UiTextTest {
    @Test
    fun dansCombien() {
        val m = 60_000L
        for ((d, want) in listOf(0L to "C'est l'heure", 20_000L to "dans 1 min", 5 * m to "dans 5 min", 60 * m to "dans 1 h", 90 * m to "dans 1 h 30",
            5 * 60 * m to "dans 5 h", 26 * 60 * m to "dans 1 j")) assertEquals(want, Ui.inText(1_000_000 + d, 1_000_000))
    }
}
