package fr.aeria.assistant

import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * Du mot de passe d'un compte de synchro : la preuve de connexion (seule envoyée) et la clé de chiffrement
 * (gardée sur l'appareil). Même calcul que `derive` dans `src/relay.rs` ; le serveur ne voit jamais le mot de passe.
 */
object Kdf {
    /** Changer ce nombre ou les préfixes rend les comptes existants inaccessibles. */
    const val ROUNDS = 200_000

    fun normalize(email: String) = email.trim().lowercase(java.util.Locale.ROOT)

    /** Preuve de connexion (hexadécimal) et clé de chiffrement (32 octets). */
    fun derive(email: String, password: String): Pair<String, ByteArray> {
        val e = normalize(email)
        val pass = password.toByteArray(Charsets.UTF_8)
        val auth = pbkdf2(pass, "aeria-sync-auth:$e".toByteArray(Charsets.UTF_8), ROUNDS)
        val key = pbkdf2(pass, "aeria-sync-key:$e".toByteArray(Charsets.UTF_8), ROUNDS)
        pass.fill(0)
        return auth.joinToString("") { "%02x".format(it) } to key
    }

    /** PBKDF2-HMAC-SHA256 (RFC 8018), 32 octets. */
    fun pbkdf2(pass: ByteArray, salt: ByteArray, rounds: Int): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(pass, "HmacSHA256"))
        mac.update(salt)
        mac.update(byteArrayOf(0, 0, 0, 1))
        var u = mac.doFinal()
        val out = u.copyOf()
        for (r in 1 until rounds) {
            u = mac.doFinal(u)
            for (i in out.indices) out[i] = (out[i].toInt() xor u[i].toInt()).toByte()
        }
        return out
    }
}
