package fr.aeria.assistant

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** Le pont vers `core/` : les règles elles-mêmes sont testées en Rust. */
class CoreTest {
    private val key = ByteArray(32) { it.toByte() }

    @Test
    fun compteDUnPc() {
        // Valeurs de `derivation_stable` (core/src/account.rs).
        val (auth, k) = Core.derive(" Moi@Exemple.fr", "correct horse")
        assertEquals("fe5c3e7d389ba172a3929ecaf2b40b8ced4645e49daf37587aa16adf9215a19f", auth)
        assertEquals("6a7f05c3f792a32869bd384d6fea83bb2db9c2bd54ad76d8a249cb4fa15fab8a", k.joinToString("") { "%02x".format(it) })
        assertEquals("b559f14b29fb20604d90dadce6b337cd027da95629c80cc50a28760c61ab4076", Core.derive("léo@x.fr", "mot dé passe").first)
        assertEquals("moi@exemple.fr", Core.email(" Moi@Exemple.fr"))
    }

    @Test
    fun synchro() {
        val notes = """[{"id":"n1","html":"<p>a/b é 🌞</p>"}]"""
        val here = Core.diff("{}", "notes", notes, 100)!!
        assertNull("rien de changé", Core.diff(here, "notes", notes, 200))
        val out = Core.next(here, key, "s")!!
        assertNull(Core.next(Core.sent(here, out), key, "s"))
        val blob = Regex("\"blob\":\"([^\"]+)\"").find(out)!!.groupValues[1]
        val r = Core.receive("{}", key, "s", """{"items":[{"blob":"$blob"}],"last":3}""")
        assertTrue(r, "\"seen\":3" in r && "\"lost\":0" in r)
        val change = """[{"k":"notes","id":"n1","t":100,"d":{"id":"n1","html":"<p>a/b é 🌞</p>"}}]"""
        assertTrue(r, change in r)
        assertEquals(notes, Core.apply("notes", "[]", change))
        assertTrue("todos" in Core.LISTS && "faces" !in Core.LISTS)
    }

    @Test
    fun ancienRegistre() {
        val old = """{"seen":4,"known":{"notes":{"n1":[100,"0123456789abcdef"]}},"outbox":[]}"""
        val notes = """[{"id":"n1","html":"<p>a<\/p>"}]"""
        assertTrue(Core.outdated(old))
        val new = Core.upgrade(old, """{"notes":$notes}""")
        assertFalse(Core.outdated(new))
        assertNull("rien à renvoyer", Core.diff(new, "notes", notes, 200))
        assertFalse(Core.outdated("{}"))
    }

    @Test
    fun chiffrement() {
        val sealed = Core.seal(key, "a", byteArrayOf(1, 2))
        assertArrayEquals(byteArrayOf(1, 2), Core.open(key, "a", sealed))
        assertNull("à sa place seulement", Core.open(key, "b", sealed))
        assertNull("clé trop courte", Core.open(ByteArray(3), "a", sealed))
        assertNull(Core.open(key, "a", ByteArray(3)))
        assertThrows("erreur levée, pas d'arrêt", IllegalStateException::class.java) { Core.seal(ByteArray(3), "a", ByteArray(1)) }
    }

    @Test
    fun nomsEtDonneesAssociees() {
        val names = listOf("Été 🌞.pdf", "../../etc/passwd", "C:\\a\\b.txt", "..", "facture\u202Efdp.apk", "a/")
        assertEquals(listOf("Été 🌞.pdf", "passwd", "b.txt", "fichier", "facture_fdp.apk", "fichier"), names.map { Core.safeName(it) })
        assertEquals("s1:ab12:3", Core.partAad("s1", "ab12", 3))
        assertEquals("aeria-fichier:ab12:3", Core.directAad("ab12", 3))
    }

    @Test
    fun codeRecu() {
        assertEquals("482913", Core.code("Votre code de vérification est 482913 🌞"))
        assertNull(Core.code("On se voit demain à 14:30 ?"))
    }

    @Test
    fun rappelRepete() {
        val now = 1_792_738_800_000 // vendredi 23/10/2026, 7 h UTC
        val next = Core.nextDue(now, "weekdays", now)
        assertTrue("$next", next - now in 71 * 3_600_000L..73 * 3_600_000L)
    }
}
