package fr.aeria.assistant

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.InputStream

class ShareToPcTest {
    @Test
    fun nombreDeMorceaux() {
        val p = ShareToPc.PART.toLong()
        assertEquals(listOf(1, 1, 1, 2), listOf(0L, 1L, p, p + 1).map { ShareToPc.parts(it) })
        assertEquals("le relais en prend 64", true, ShareToPc.parts(ShareToPc.MAX_FILE) <= 64)
    }

    /** Un flux qui rend peu à la fois ne doit pas faire de morceaux à moitié vides. */
    @Test
    fun morceauxPleins() {
        val slow = object : InputStream() {
            val i = ByteArrayInputStream(byteArrayOf(1, 2, 3, 4, 5))
            override fun read() = i.read()
            override fun read(b: ByteArray, off: Int, len: Int) = i.read(b, off, minOf(len, 2))
        }
        val buf = ByteArray(4)
        assertEquals(4, ShareToPc.fill(slow, buf))
        assertArrayEquals(byteArrayOf(1, 2, 3, 4), buf)
        assertEquals(1, ShareToPc.fill(slow, buf))
        assertEquals(0, ShareToPc.fill(slow, buf))
    }
}
