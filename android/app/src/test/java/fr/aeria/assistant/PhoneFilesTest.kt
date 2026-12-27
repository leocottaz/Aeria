package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Test

class PhoneFilesTest {
    @Test
    fun essaisDePlusEnPlusEspaces() =
        assertEquals(listOf(60_000L, 120_000L, 3_600_000L, 3_600_000L), listOf(1, 2, 7, 500).map { PhoneFiles.pause(it) })
}
