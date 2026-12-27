package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Calendar

class ShareTextTest {
    private val url = "https://www.exemple.fr/recettes?id=3"

    @Test
    fun titreEtAdresse() {
        assertEquals("Tarte aux pommes\n$url", ShareText.compose(" Tarte  aux pommes ", url))
        assertEquals("déjà dit", "Tarte : $url", ShareText.compose("Tarte", "Tarte : $url"))
        assertEquals("Tarte", ShareText.compose("Tarte", null))
        assertEquals("", ShareText.compose(null, "  "))
        assertEquals("Tarte $url", ShareText.line("Tarte\n$url"))
    }

    @Test
    fun longTexte() {
        val long = "mot ".repeat(200)
        val l = ShareText.line(long)
        assertTrue(l.length <= ShareText.LINE_MAX && l.endsWith("mot…"))
        assertTrue(ShareText.line("😀".repeat(200)).dropLast(1).let { !it.last().isHighSurrogate() })
        val (title, body) = ShareText.note(long)
        assertTrue(title.length <= 80 && title.endsWith("…"))
        assertEquals("rien de perdu", long.trim(), body)
    }

    @Test
    fun notes() {
        assertEquals("exemple.fr" to url, ShareText.note(url))
        assertEquals("Tarte" to url, ShareText.note("Tarte\n$url"))
        assertEquals("Penser au pain" to "", ShareText.note("Penser au pain"))
    }

    @Test
    fun heures() {
        fun at(h: Int, m: Int) = Calendar.getInstance().apply { set(2026, 11, 31, h, m, 0); set(Calendar.MILLISECOND, 0) }.timeInMillis
        assertEquals(3, ShareText.times(at(10, 0)).size)
        assertEquals("trop tard pour ce soir", listOf("Dans 1 h", "Demain, 9 h"), ShareText.times(at(18, 45)).map { it.first })
        val c = Calendar.getInstance().apply { timeInMillis = ShareText.times(at(23, 0)).last().second }
        assertEquals(listOf(2027, 0, 1, 9), listOf(Calendar.YEAR, Calendar.MONTH, Calendar.DAY_OF_MONTH, Calendar.HOUR_OF_DAY).map { c.get(it) })
    }
}
