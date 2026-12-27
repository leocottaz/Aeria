package fr.aeria.assistant

import fr.aeria.assistant.PcOrders.Pc
import org.junit.Assert.assertEquals
import org.junit.Test

class PcOrdersTest {
    private val day = 86_400_000L

    @Test
    fun pcAMontrer() {
        val now = 100 * day
        val all = listOf(Pc("b", "PORTABLE", off = true, at = now), Pc("a", " BUREAU ", "m", at = now - day),
            Pc("c", "VIEUX", at = now - 8 * day), Pc("", "sans id", at = now))
        assertEquals(listOf(Pc("a", "BUREAU", "m"), Pc("b", "PORTABLE", off = true)), PcOrders.shown(all, now))
        assertEquals("nom vide", "PC", PcOrders.shown(listOf(Pc("d", " ", at = now)), now)[0].name)
        assertEquals("aucun PC décrit", listOf(Pc("", "Ton PC")), PcOrders.shown(emptyList(), now))
    }
}
