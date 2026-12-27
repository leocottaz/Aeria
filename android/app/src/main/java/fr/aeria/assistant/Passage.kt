package fr.aeria.assistant

import java.io.IOException
import java.security.SecureRandom
import java.util.concurrent.Callable
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.Future
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Un envoi en direct par le relais, qui ne garde rien (`server/src/pass.rs`, `src/pass.rs` du dock) : celui qui reçoit
 * ouvre le passage et demande les morceaux, l'autre dépose ceux qu'on attend. Sans Android ni JSON, pour les tests.
 *
 * `ask` : méthode, chemin, contenu → code et réponse (IOException si le réseau est coupé). `over` : annulé.
 */
class Passage(private val id: String, private val key: ByteArray, private val sizes: List<Long>,
              private val ask: (String, String, ByteArray?) -> Pair<Int, ByteArray>, private val over: () -> Boolean,
              private val step: (Int) -> Unit) {

    /** L'autre appareil ne répond pas ; `started` : des morceaux étaient déjà passés. */
    class Silent(val started: Boolean) : IOException("silence")
    /** Inutile de réessayer. */
    class Refused(msg: String) : Exception(msg)
    /** Un autre appareil du compte reçoit déjà cet envoi. */
    class Taken : Exception()
    class Cancelled : Exception()

    data class Part(val file: Int, val from: Long, val size: Int)

    private val parts = parts(sizes)
    private val base = "/v1/pass/$id"
    private fun aad(n: Int) = "aeria-fichier:$id:$n".toByteArray()
    private fun pct(n: Int) = (n * 100L / parts.size).toInt()
    private fun check() { if (over()) throw Cancelled() }

    /** Attend un peu, en restant attentif à l'annulation. */
    private fun nap(ms: Long) {
        val end = System.nanoTime() + ms * 1_000_000
        while (System.nanoTime() < end) { check(); Thread.sleep(minOf(200, ms)) }
    }

    private fun since(t: Long) = (System.nanoTime() - t) / 1_000_000

    /** Reçoit tout, dans l'ordre. `write` ajoute un morceau à la fin de son fichier. */
    fun receive(write: (Int, ByteArray) -> Unit) = lines { pool ->
        var n = 0
        var last = System.nanoTime()
        // Un tour par ouverture du passage : après une coupure, on le rouvre au premier morceau qui manque.
        while (n < parts.size) {
            check()
            if (since(last) > STALL) throw Silent(n > 0)
            val opened = try { ask("POST", base, "{\"own\":true,\"next\":$n}".toByteArray()) } catch (e: IOException) { nap(PAUSE); continue }
            when (opened.first) {
                // Affiché tout de suite : le premier morceau peut mettre plusieurs secondes.
                200 -> if (n == 0) step(0)
                409 -> throw Taken()
                401, 403 -> throw Refused("le serveur n'est pas à jour, ou refuse ce téléphone")
                else -> { nap(PAUSE); continue }
            }
            val written = intArrayOf(n)
            val flying = ArrayDeque<Future<ByteArray?>>()
            var next = n
            try {
                while (n < parts.size) {
                    while (flying.size < LINES && next < parts.size) { val k = next++; flying.addLast(pool.submit(Callable { take(k, written, last) })) }
                    val plain = result(flying.removeFirst()) ?: break
                    if (plain.size != parts[n].size) throw Refused("contenu illisible")
                    write(parts[n].file, plain)
                    n++
                    synchronized(written) { written[0] = n }
                    last = System.nanoTime()
                    step(pct(n))
                }
            } finally {
                flying.forEach { it.cancel(true) }
            }
            if (n < parts.size) nap(PAUSE)
        }
        try { ask("DELETE", base, null) } catch (_: IOException) { }
    }

    /** Un morceau déchiffré ; `null` : passage fermé ou réseau coupé, à rouvrir. */
    private fun take(n: Int, written: IntArray, last: Long): ByteArray? {
        while (since(last) < STALL) {
            check()
            val have = synchronized(written) { written[0] }
            val (code, raw) = try { ask("GET", "$base/$n?wait=$WAIT&have=$have", null) } catch (_: IOException) { return null }
            if (code == 200) return open(key, aad(n), raw) ?: throw Refused("contenu illisible")
            if (code != 404 || "pas encore" !in String(raw)) return null
        }
        return null
    }

    /**
     * Dépose les morceaux attendus, jusqu'à ce que `settled` dise que l'autre a tout rangé (elle peut aussi lever une
     * erreur). `was` : il avait déjà commencé (tâche reprise). `wait` : temps laissé à l'autre pour ouvrir (ms).
     */
    fun send(was: Boolean, wait: Long = OPEN, read: (Part) -> ByteArray, settled: () -> Boolean) = lines { pool ->
        var last = System.nanoTime()
        var started = was
        while (!settled()) {
            check()
            if (since(last) > if (started) STALL else wait) throw Silent(started)
            val r = try { ask("GET", "$base?wait=$WAIT", null) } catch (_: IOException) { nap(PAUSE); continue }
            if (r.first == 401) throw Refused("ce téléphone n'a plus accès au compte")
            // Pas encore ouvert, ou en train de se rouvrir. Le PC répond en général en moins d'une seconde.
            if (r.first != 200) { nap(if (!started && since(last) < EAGER) 200 else 700); continue }
            if (!started) { started = true; last = System.nanoTime(); step(0) } // il est là
            val free = free(String(r.second))
            val now = free.filter { it < parts.size }.take(2 * LINES)
            if (now.isEmpty()) { nap(if (free.isEmpty()) 200 else 1_000); continue }
            val sent = now.map { n -> pool.submit(Callable {
                check()
                try { ask("POST", "$base/$n", seal(key, aad(n), read(parts[n]))).first == 200 } catch (_: IOException) { false }
            }) }
            if (sent.map { result(it) }.any { it }) { last = System.nanoTime(); started = true; step(pct(now.first())) } else nap(PAUSE)
        }
    }

    private fun <T> result(f: Future<T>): T = try { f.get() } catch (e: ExecutionException) { throw e.cause ?: e }

    private fun <T> lines(f: (java.util.concurrent.ExecutorService) -> T): T {
        val pool = Executors.newFixedThreadPool(LINES)
        try { return f(pool) } finally { pool.shutdownNow() }
    }

    companion object {
        const val PART = 2 shl 20
        /** Morceaux en route en même temps : sinon chaque aller-retour jusqu'au relais est du temps perdu. */
        private const val LINES = 3
        private const val WAIT = 20
        private const val PAUSE = 2_000L
        /** Au départ, temps pendant lequel on guette l'ouverture de près (ms). */
        private const val EAGER = 10_000L
        /** Sans signe de l'autre appareil au départ, puis en cours de route (ms) ; mêmes délais que le dock. `SOON` : quand
         *  le relais peut prendre la suite. */
        const val OPEN = 60_000L
        const val SOON = 8_000L
        private const val STALL = 180_000L

        /** Morceaux dans l'ordre ; un fichier vide a quand même le sien. */
        fun parts(sizes: List<Long>): List<Part> = sizes.flatMapIndexed { f, size ->
            (0 until maxOf(1, (size + PART - 1) / PART)).map { Part(f, it * PART, minOf(PART.toLong(), size - it * PART).toInt()) }
        }

        /** Morceaux que le relais attend : `{"free":[3,4],"want":3}`. */
        fun free(json: String): List<Int> =
            Regex("\"free\"\\s*:\\s*\\[([0-9,\\s]*)]").find(json)?.groupValues?.get(1).orEmpty().split(',').mapNotNull { it.trim().toIntOrNull() }

        fun seal(key: ByteArray, aad: ByteArray, plain: ByteArray): ByteArray {
            val nonce = ByteArray(12).also { SecureRandom().nextBytes(it) }
            val c = Cipher.getInstance("ChaCha20-Poly1305")
            c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "ChaCha20"), IvParameterSpec(nonce))
            c.updateAAD(aad)
            return nonce + c.doFinal(plain)
        }

        fun open(key: ByteArray, aad: ByteArray, raw: ByteArray): ByteArray? = try {
            val c = Cipher.getInstance("ChaCha20-Poly1305")
            c.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "ChaCha20"), IvParameterSpec(raw.copyOfRange(0, 12)))
            c.updateAAD(aad)
            c.doFinal(raw, 12, raw.size - 12)
        } catch (_: Exception) {
            null
        }
    }
}
