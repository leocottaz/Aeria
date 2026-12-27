package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Test

class PhoneFilesTest {
    @Test
    fun nomSansChemin() {
        assertEquals("Été 1.pdf", PhoneFiles.safeName("Été 1.pdf"))
        assertEquals("passwd", PhoneFiles.safeName("../../etc/passwd"))
        assertEquals("b.txt", PhoneFiles.safeName("C:\\a\\b.txt\n"))
        assertEquals("fichier", PhoneFiles.safeName(".."))
        assertEquals("facturefdp.apk", PhoneFiles.safeName("facture\u202Efdp.apk"))
        assertEquals("fichier", PhoneFiles.safeName("a/"))
    }

    @Test
    fun memeDonneeAssocieeQueLeDock() = assertEquals("s1:ab12:3", PhoneFiles.aad("s1", "ab12", 3))

    @Test
    fun essaisDePlusEnPlusEspaces() =
        assertEquals(listOf(60_000L, 120_000L, 3_600_000L, 3_600_000L), listOf(1, 2, 7, 500).map { PhoneFiles.pause(it) })
}
