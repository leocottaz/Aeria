package fr.aeria.assistant

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.PowerManager
import android.util.Base64
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.RandomAccessFile
import java.util.Collections
import kotlin.concurrent.thread

/**
 * Fichiers entre le téléphone et le PC, en direct (`Passage`) quand les deux sont là : rien n'est stocké. Sinon, le
 * relais les garde (`PhoneFiles`, `ShareToPc`), jusqu'à 100 Mo. Annonces et fins passent par la liste synchronisée `direct`
 * (voir `src/ui/direct.rs`).
 */
object Direct {
    const val LIST = "direct"
    private const val TAG = "Aeria"
    private const val DAY = 86_400_000L
    /** Mêmes limites que le dock. */
    private const val MAX_FILES = 20
    private const val MAX_FILE = 1_000_000_000L

    /** Annonces déjà prises en charge depuis le lancement, et envois annulés d'ici. */
    private val seen = Collections.synchronizedSet(HashSet<String>())
    private val stopped = Collections.synchronizedSet(HashSet<String>())

    private class Bundle(val id: String, val key: ByteArray, val names: List<String>, val sizes: List<Long>)

    private fun bundle(v: JSONObject?): Bundle? = try {
        val f = v!!.getJSONArray("files")
        val names = (0 until f.length()).map { PhoneFiles.safeName(f.getJSONObject(it).getString("n")) }
        val sizes = (0 until f.length()).map { f.getJSONObject(it).getLong("s") }
        Bundle(v.getString("id"), Base64.decode(v.getString("key"), Base64.DEFAULT), names, sizes).takeIf { b ->
            b.id.length == 32 && b.id.all { it in '0'..'9' || it in 'a'..'f' } && b.key.size == 32 &&
                sizes.size in 1..MAX_FILES && sizes.all { it in 0..MAX_FILE }
        }
    } catch (_: Exception) {
        null
    }

    private fun me(c: Context): String {
        val p = c.getSharedPreferences("direct", Context.MODE_PRIVATE)
        return p.getString("id", null) ?: AeriaSync.uid().also { p.edit().putString("id", it).commit() }
    }

    private fun find(c: Context, id: String) = PhoneChat.find(AeriaSync.load(c, LIST), id)

    private fun state(c: Context, id: String, state: String, why: String = "") = synchronized(AeriaSync) {
        val a = AeriaSync.load(c, LIST)
        PhoneChat.find(a, id)?.put("state", state)?.put("why", why)
        AeriaSync.save(c, LIST, a)
    }

    private fun net(a: AeriaSync.Account) = { m: String, path: String, body: ByteArray? -> AeriaSync.raw(a, m, path, body) }

    // ------------------------------------------------------------ PC → téléphone

    /** Après chaque synchro : prend les annonces du PC, oublie les nôtres restées en plan. */
    fun check(c: Context) {
        val a = AeriaSync.account(c) ?: return
        val list = AeriaSync.load(c, LIST)
        for (i in 0 until list.length()) {
            val o = list.optJSONObject(i) ?: continue
            val id = o.optString("id")
            if (o.optString("to") == "pc") {
                // Envoi terminé ou abandonné, et plus de tâche pour le lire.
                if (o.optString("from") == me(c) && !ShareToPc.waiting(c, id)) AeriaSync.remove(c, LIST, id)
                continue
            }
            if (o.optString("to") != "phone" || o.optString("state").isNotEmpty()) continue
            if (System.currentTimeMillis() - o.optLong("created") > DAY || !seen.add(id)) continue
            val b = bundle(o.optJSONObject("b"))?.takeIf { it.id == id } ?: continue
            thread(name = "aeria-direct") { receive(c, a, b) }
        }
    }

    private fun receive(c: Context, a: AeriaSync.Account, b: Bundle) {
        val label = b.names.singleOrNull() ?: "${b.names.size} fichiers"
        val uris = arrayOfNulls<Uri>(b.names.size)
        var out: java.io.OutputStream? = null
        var current = -1
        var checked = 0L
        // La liste n'est relue qu'une fois par seconde : l'annonce retirée = envoi annulé sur le PC.
        val over = {
            val now = System.nanoTime()
            if (now - checked > 1_000_000_000L) { checked = now; if (find(c, b.id) == null) stopped += b.id }
            b.id in stopped
        }
        awake(c) { stay ->
            try {
                Passage(b.id, b.key, b.sizes, net(a), over) { p -> stay(); progress(c, b.id, "Réception du PC", label, p) }.receive { f, plain ->
                    if (f != current) {
                        out?.close()
                        val uri = PhoneFiles.place(c, b.names[f]).also { uris[f] = it }
                        out = c.contentResolver.openOutputStream(uri) ?: throw java.io.IOException("écriture impossible")
                        current = f
                    }
                    out!!.write(plain)
                }
                out?.close()
                // Le PC a renoncé entre-temps : il passe par le relais, le fichier arriverait deux fois.
                if (find(c, b.id) == null) throw Passage.Cancelled()
                uris.forEach { PhoneFiles.finish(c, it!!) }
                clear(c, b.id)
                state(c, b.id, "done")
                for ((f, u) in uris.withIndex()) PhoneFiles.received(c, b.id + f, b.names[f], b.sizes[f], u!!)
            } catch (e: Throwable) {
                runCatching { out?.close() }
                uris.filterNotNull().forEach { runCatching { c.contentResolver.delete(it, null, null) } }
                clear(c, b.id)
                Log.w(TAG, "réception directe arrêtée", e)
                val mine = stopped.remove(b.id) && find(c, b.id) != null
                val why = when (e) {
                    is Passage.Taken -> return@awake
                    is Passage.Cancelled -> if (mine) "annulé sur le téléphone" else return@awake
                    is Passage.Silent -> "la connexion avec le PC est perdue"
                    is Passage.Refused -> e.message.orEmpty()
                    else -> "écriture impossible (téléphone plein ?)"
                }
                state(c, b.id, "error", why)
                if (!mine) PhoneFiles.lost(c, b.id, label, why)
            }
        }
    }

    // ------------------------------------------------------------ téléphone → PC

    /**
     * Envoie un fichier de la file de `ShareToPc`. Bloquant ; lève une erreur s'il ne partira pas, `Passage.Silent` si
     * le PC n'est pas là et que le relais peut garder le fichier. `key` et `id` sont
     * gardés avec lui : une tâche interrompue par Android reprend le même passage là où le PC en est.
     */
    fun send(c: Context, a: AeriaSync.Account, id: String, key: ByteArray, name: String, data: File, stop: () -> Boolean, step: (Int) -> Unit) {
        val size = data.length()
        val was = find(c, id) != null
        if (!was) {
            val b = JSONObject().put("id", id).put("key", Base64.encodeToString(key, Base64.NO_WRAP))
                .put("files", JSONArray().put(JSONObject().put("n", name).put("s", size)))
            AeriaSync.add(c, LIST, JSONObject().put("id", id).put("to", "pc").put("from", me(c)).put("name", name).put("b", b)
                .put("created", System.currentTimeMillis()), System.currentTimeMillis() - DAY)
        }
        var asked = 0L
        val settled = settled@{
            // Appli fermée, sans réception instantanée : c'est ici qu'on apprend la réponse du PC.
            if (System.nanoTime() - asked > 3_000_000_000L) { AeriaSync.syncBlocking(c); asked = System.nanoTime() }
            val o = find(c, id) ?: throw ShareToPc.Refused("envoi annulé")
            if (o.optString("state") == "error") throw ShareToPc.Refused(o.optString("why").ifEmpty { "refusé par le PC" })
            o.optString("state") == "done"
        }
        var keep = false
        awake(c) { stay ->
            try {
                RandomAccessFile(data, "r").use { f ->
                    Passage(id, key, listOf(size), net(a), { stop() || id in stopped }) { stay(); step(it) }.send(was, if (size > ShareToPc.KEPT) Passage.OPEN else Passage.SOON, { p ->
                        ByteArray(p.size).also { synchronized(f) { f.seek(p.from); f.readFully(it) } }
                    }, settled)
                }
            } catch (e: Passage.Silent) {
                if (size <= ShareToPc.KEPT) throw e
                throw ShareToPc.Refused(if (e.started) "la connexion avec le PC est perdue"
                    else "le PC ne répond pas. Au-delà de 100 Mo, il doit être allumé, avec Aeria ouvert et à jour")
            } catch (e: Passage.Refused) {
                throw ShareToPc.Refused(e.message.orEmpty())
            } catch (e: Passage.Cancelled) {
                if (stopped.remove(id)) throw ShareToPc.Refused("envoi annulé")
                keep = true // Android arrête la tâche : elle reprendra
                throw e
            } finally {
                if (!keep) AeriaSync.remove(c, LIST, id)
            }
        }
    }

    // ------------------------------------------------------------ outils

    /** Garde le téléphone éveillé tant que ça avance. */
    private fun awake(c: Context, f: (stay: () -> Unit) -> Unit) {
        val wake = c.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "aeria:direct")
        wake.setReferenceCounted(false)
        val stay = { wake.acquire(240_000) }
        stay()
        try { f(stay) } finally { if (wake.isHeld) wake.release() }
    }

    private fun progress(c: Context, id: String, title: String, text: String, pct: Int) =
        ShareToPc.notify(c, id, title, text, pct, true)

    private fun clear(c: Context, id: String) = c.getSystemService(NotificationManager::class.java).cancel(id.hashCode())

    /** Bouton « Annuler » de la notification. */
    fun cancelIntent(c: Context, id: String): PendingIntent = PendingIntent.getBroadcast(c, id.hashCode(),
        Intent(c, Stop::class.java).putExtra("id", id), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    class Stop : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) { i.getStringExtra("id")?.let { stopped += it } }
    }
}
