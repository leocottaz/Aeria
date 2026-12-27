package fr.aeria.assistant

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assume.assumeTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class PassageTest {
    private val key = ByteArray(32) { it.toByte() }
    private val id = "00112233445566778899aabbccddeeff"

    @Test
    fun morceaux() {
        val p = Passage.PART.toLong()
        assertEquals(listOf(Passage.Part(0, 0, 0), Passage.Part(1, 0, p.toInt()), Passage.Part(1, p, 5), Passage.Part(2, 0, p.toInt())),
            Passage.parts(listOf(0, p + 5, p)))
        assertEquals(listOf(3, 4), Passage.free("""{"want":3,"free":[3, 4]}"""))
        assertEquals(emptyList<Int>(), Passage.free("""{"free":[],"want":null}"""))
        val sealed = Passage.seal(key, "a".toByteArray(), byteArrayOf(1, 2))
        assertArrayEquals(byteArrayOf(1, 2), Passage.open(key, "a".toByteArray(), sealed))
        assertNull("à sa place seulement", Passage.open(key, "b".toByteArray(), sealed))
    }

    @Test
    fun refusEtAnnulation() {
        fun p(code: Int, over: Boolean = false) = Passage(id, key, listOf(3), { _, _, _ -> code to ByteArray(0) }, { over }) {}
        assertThrows(Passage.Taken::class.java) { p(409).receive { _, _ -> } }
        assertThrows(Passage.Refused::class.java) { p(403).receive { _, _ -> } }
        assertThrows(Passage.Cancelled::class.java) { p(200, true).receive { _, _ -> } }
        assertThrows(Passage.Cancelled::class.java) { p(404, true).send(false, read = { ByteArray(3) }) { false } }
        assertEquals("personne en face", false, assertThrows(Passage.Silent::class.java) { p(404).send(false, 1, { ByteArray(3) }) { false } }.started)
    }

    /** Vrai relais, lancé sur cette machine : `AERIA_RELAY_TEST=127.0.0.1:8480`. Une requête sur sept échoue. */
    @Test
    fun surUnVraiRelais() {
        val host = System.getenv("AERIA_RELAY_TEST").orEmpty()
        assumeTrue(host.startsWith("127.0.0.1:"))
        fun http(token: String, method: String, path: String, body: ByteArray?): Pair<Int, ByteArray> {
            val con = URL("http://$host$path").openConnection() as HttpURLConnection
            con.requestMethod = method
            con.setRequestProperty("Authorization", "Bearer $token")
            if (body != null) { con.doOutput = true; con.outputStream.use { it.write(body) } }
            val code = con.responseCode
            return code to ((if (code == 200) con.inputStream else con.errorStream)?.readBytes() ?: ByteArray(0))
        }
        fun token(r: Pair<Int, ByteArray>) = Regex("\"token\":\"([^\"]+)\"").find(String(r.second))!!.groupValues[1]
        val pc = token(http("", "POST", "/v1/accounts",
            """{"email":"t${System.nanoTime()}@exemple.fr","auth":"${"ab".repeat(32)}","name":"pc"}""".toByteArray()))
        val tel = token(http(pc, "POST", "/v1/devices", """{"name":"tel"}""".toByteArray()))
        val calls = AtomicInteger()
        fun net(token: String) = { m: String, path: String, body: ByteArray? ->
            if (calls.incrementAndGet() % 7 == 0) throw IOException("coupure")
            http(token, m, path, body)
        }
        val files = listOf(ByteArray(9 * Passage.PART + 5) { (it % 251).toByte() }, ByteArray(0), ByteArray(12) { 7 })
        val sizes = files.map { it.size.toLong() }
        val got = files.map { ByteArrayOutputStream() }
        var done = false
        var last = 0
        val sender = thread {
            Passage(id, key, sizes, net(pc), { false }) {}.send(false, read = { p -> files[p.file].copyOfRange(p.from.toInt(), p.from.toInt() + p.size) }) { done }
        }
        Passage(id, key, sizes, net(tel), { false }) { last = it }.receive { f, b -> got[f].write(b) }
        done = true
        sender.join(30_000)
        assertEquals(false, sender.isAlive)
        assertEquals(100, last)
        files.zip(got).forEach { (a, b) -> assertArrayEquals(a, b.toByteArray()) }
    }
}
