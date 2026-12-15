package fr.aeria.assistant

import org.junit.Assert.assertEquals
import org.junit.Test

class KdfTest {
    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    @Test
    fun vecteursConnus() {
        // RFC 7914, § 11 et vecteur publié pour PBKDF2-HMAC-SHA256.
        assertEquals("55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc",
            hex(Kdf.pbkdf2("passwd".toByteArray(), "salt".toByteArray(), 1)))
        assertEquals("c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a",
            hex(Kdf.pbkdf2("password".toByteArray(), "salt".toByteArray(), 4096)))
    }

    @Test
    fun memesValeursQueLePc() {
        // Valeurs de `derivation_stable` (src/relay.rs).
        val (auth, key) = Kdf.derive(" Moi@Exemple.fr", "correct horse")
        assertEquals("fe5c3e7d389ba172a3929ecaf2b40b8ced4645e49daf37587aa16adf9215a19f", auth)
        assertEquals("6a7f05c3f792a32869bd384d6fea83bb2db9c2bd54ad76d8a249cb4fa15fab8a", hex(key))
        assertEquals("b559f14b29fb20604d90dadce6b337cd027da95629c80cc50a28760c61ab4076",
            Kdf.derive("léo@x.fr", "mot dé passe").first)
    }
}
