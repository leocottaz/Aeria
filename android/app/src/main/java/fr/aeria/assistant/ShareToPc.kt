package fr.aeria.assistant

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.util.Base64
import android.util.Log
import android.webkit.MimeTypeMap
import android.widget.Toast
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.security.SecureRandom
import java.util.concurrent.atomic.AtomicBoolean

/**
 * « Partager › Aeria » : les fichiers sont copiés ici tout de suite (l'accès donné par l'autre appli ne dure pas), puis
 * `SendJob` les dépose chiffrés sur le relais et les annonce au PC par la liste synchronisée `pcFiles` (`relay.rs`).
 */
object ShareToPc {
    private const val TAG = "Aeria"
    const val LIST = "pcFiles"
    private const val CHANNEL = "envois-pc"
    /** Mêmes limites que le dock : au-delà de `KEPT`, le relais ne garde pas le fichier, il part en direct (`Direct`). */
    const val KEPT = 100_000_000L
    const val MAX_FILE = 1_000_000_000L
    /** Place à laisser libre sur le téléphone, le temps de la copie. */
    private const val ROOM = 500_000_000L
    const val PART = 2 shl 20
    private const val KEEP = 7 * 86_400_000L

    class Refused(msg: String) : Exception(msg)

    /** Dossier d'attente : `<id>` (le contenu) et `<id>.json` (son nom), ce dernier écrit une fois la copie finie. */
    private fun dir(c: Context) = File(c.filesDir, "vers-pc").apply { mkdirs() }

    /** Lit jusqu'à remplir `buf` ou la fin ; renvoie le nombre d'octets lus. */
    fun fill(i: InputStream, buf: ByteArray): Int {
        var n = 0
        while (n < buf.size) {
            val k = i.read(buf, n, buf.size - n)
            if (k < 0) break
            n += k
        }
        return n
    }

    /** Morceaux d'un fichier de cette taille ; un fichier vide en a un. */
    fun parts(size: Long): Int = maxOf(1, ((size + PART - 1) / PART).toInt())

    /** Copie un fichier partagé dans la file. */
    fun queue(c: Context, uri: Uri) {
        // Une autre appli ne doit pas nous faire lire nos propres fichiers.
        if (uri.scheme != "content" || uri.authority.orEmpty().startsWith(c.packageName)) throw Refused("fichier illisible")
        val r = c.contentResolver
        var name = r.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        } ?: "fichier"
        name = PhoneFiles.safeName(name)
        if ('.' !in name) MimeTypeMap.getSingleton().getExtensionFromMimeType(r.getType(uri))?.let { name += ".$it" }
        val id = ByteArray(16).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }
        val f = File(dir(c), id)
        try {
            var size = 0L
            (r.openInputStream(uri) ?: throw Refused("$name : fichier illisible")).use { i ->
                f.outputStream().use { o ->
                    val buf = ByteArray(64 shl 10)
                    while (true) {
                        val n = i.read(buf)
                        if (n < 0) break
                        size += n
                        if (size > MAX_FILE) throw Refused("$name : trop gros (1 Go au plus)")
                        if (size > KEPT && dir(c).usableSpace < ROOM) throw Refused("$name : plus assez de place sur le téléphone")
                        o.write(buf, 0, n)
                    }
                }
            }
            val tmp = File(dir(c), "$id.tmp")
            tmp.writeText(JSONObject().put("id", id).put("name", name).put("size", size).put("queued", System.currentTimeMillis())
                .put("key", Base64.encodeToString(ByteArray(32).also { SecureRandom().nextBytes(it) }, Base64.NO_WRAP)).toString())
            if (!tmp.renameTo(File(dir(c), "$id.json"))) throw IOException("copie impossible")
        } catch (e: Exception) {
            f.delete()
            throw e
        }
    }

    /** Ce fichier est-il encore à envoyer ? */
    fun waiting(c: Context, id: String) = File(dir(c), "$id.json").exists()
    /** Un des fichiers en attente part-il en direct ? Leur taille en tout, sinon 0. */
    fun big(c: Context): Long = dir(c).listFiles().orEmpty().filter { it.length() > KEPT }.sumOf { it.length() }

    /** Envoie ce qui attend. Faux s'il reste quelque chose à retenter. `stop` : le système demande d'arrêter. */
    @Synchronized
    fun send(c: Context, stop: () -> Boolean): Boolean {
        var all = true
        var away = false
        // Copies interrompues (appli tuée) : jamais complétées, elles prendraient de la place pour rien.
        dir(c).listFiles().orEmpty().filter {
            !it.name.endsWith(".json") && !File(dir(c), it.name + ".json").exists() && System.currentTimeMillis() - it.lastModified() > 86_400_000L
        }.forEach { it.delete() }
        val wait = dir(c).listFiles { f -> f.name.endsWith(".json") }.orEmpty().sortedBy { it.lastModified() }
        for (j in wait) {
            if (stop()) return false
            val v = try { JSONObject(j.readText()) } catch (_: Exception) { j.delete(); continue }
            val id = v.getString("id"); val name = v.getString("name")
            val data = File(dir(c), id)
            fun done() { data.delete(); j.delete() }
            val a = AeriaSync.account(c)
            if (a == null) {
                notify(c, id, "Fichier non envoyé", "$name : connecte d'abord Aeria à ton compte", -1)
                done()
                continue
            }
            try {
                val size = data.length()
                val key = Base64.decode(v.optString("key"), Base64.DEFAULT)
                // En direct si le PC est là. Pas de réponse pour l'un : les suivants vont droit au relais. Copie faite
                // par une version d'avant : pas de clé.
                if (size > KEPT || !away && key.size == 32) try {
                    notify(c, id, "Envoi au PC", if (size > KEPT) "$name · en attente du PC" else name, 0, true)
                    Direct.send(c, a, id, key, name, data, stop) { notify(c, id, "Envoi au PC", name, it, true) }
                    done()
                    notify(c, id, "Reçu par le PC", "$name · dans Téléchargements/Aeria", -1)
                    continue
                } catch (_: Passage.Silent) {
                    away = true
                }
                val parts = parts(size)
                notify(c, id, "Envoi au PC", name, 0)
                data.inputStream().use { i ->
                    val buf = ByteArray(PART)
                    for (n in 0 until parts) {
                        if (stop()) return false
                        AeriaSync.sendPart(a, id, n, buf.copyOf(fill(i, buf)))
                        notify(c, id, "Envoi au PC", name, (n + 1) * 100 / parts)
                    }
                }
                AeriaSync.add(c, LIST, JSONObject().put("id", id).put("name", name).put("size", size).put("parts", parts)
                    .put("created", System.currentTimeMillis()).put("from", "tel"), System.currentTimeMillis() - KEEP)
                done()
                notify(c, id, "Envoyé au PC", "$name · il arrivera dans Téléchargements/Aeria", -1)
            } catch (_: Passage.Cancelled) {
                return false
            } catch (e: Exception) {
                Log.w(TAG, "envoi au PC", e)
                if (e is Refused || System.currentTimeMillis() - v.optLong("queued") > KEEP) {
                    notify(c, id, "Fichier non envoyé", "$name : ${e.message}", -1)
                    done()
                } else {
                    // Réseau coupé, relais plein… : Android relancera la tâche.
                    notify(c, id, "Envoi au PC en attente", "$name · nouvel essai dès que possible", -1)
                    all = false
                }
            }
        }
        return all
    }

    /** `pct` : avancement, ou -1 quand c'est fini. `stop` : avec un bouton « Annuler » (envois en direct). */
    fun notify(c: Context, id: String, title: String, text: String, pct: Int, stop: Boolean = false) {
        try { c.getSystemService(NotificationManager::class.java).notify(id.hashCode(), notification(c, id, title, text, pct, stop)) } catch (_: SecurityException) { }
    }

    fun notification(c: Context, id: String, title: String, text: String, pct: Int, stop: Boolean): Notification {
        val nm = c.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Envois au PC", NotificationManager.IMPORTANCE_LOW).apply {
            description = "Fichiers partagés vers le PC"
        })
        val open = PendingIntent.getActivity(c, 2, Intent(c, MainActivity::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val b = Notification.Builder(c, CHANNEL)
            .setSmallIcon(if (pct >= 0) android.R.drawable.stat_sys_upload else android.R.drawable.stat_sys_upload_done)
            .setColor(AeriaStyle.accent(c))
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setContentIntent(open)
            .setOnlyAlertOnce(true)
            .setAutoCancel(true)
        if (pct >= 0) b.setProgress(100, pct, stop && pct == 0)
        if (stop) b.addAction(Notification.Action.Builder(null, "Annuler", Direct.cancelIntent(c, id)).build())
        return b.build()
    }
}

/** Cible du menu Partager : un texte ouvre la feuille de `ShareText` ; des fichiers partent au PC, sans écran. */
class ShareActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val app = applicationContext
        val uris = shared(intent)
        // Écran recréé (rotation) : la copie est déjà lancée.
        if (state != null) return finish()
        if (uris.isEmpty()) {
            val text = ShareText.compose(intent.getStringExtra(Intent.EXTRA_SUBJECT), intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString())
            return if (text.isEmpty()) end("Rien à ajouter : partage un texte, un lien ou un fichier") else ShareText.show(this, text)
        }
        if (AeriaSync.account(app) == null) return end("Connecte d'abord Aeria à ton compte (Réglages)")
        // L'accès aux fichiers partagés dure au moins tant que cet écran est ouvert.
        Thread {
            var ok = 0
            var error: String? = null
            for (u in uris) try {
                ShareToPc.queue(app, u)
                ok++
            } catch (e: ShareToPc.Refused) {
                error = e.message
            } catch (e: Exception) {
                Log.w("Aeria", "partage illisible", e)
                error = "Fichier illisible"
            }
            if (ok > 0) SendJob.start(app)
            val sent = if (ok == 1) "Envoi au PC…" else "Envoi de $ok fichiers au PC…"
            runOnUiThread { end(listOfNotNull(sent.takeIf { ok > 0 }, error).joinToString("\n")) }
        }.start()
    }

    private fun end(text: String) {
        Toast.makeText(applicationContext, text, Toast.LENGTH_LONG).show()
        finish()
    }

    @Suppress("DEPRECATION")
    private fun shared(i: Intent): List<Uri> = try {
        when (i.action) {
            Intent.ACTION_SEND -> listOfNotNull(i.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
            Intent.ACTION_SEND_MULTIPLE -> i.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty().filterNotNull()
            else -> emptyList()
        }
    } catch (e: RuntimeException) {
        emptyList()
    }
}

/** Envoi en tâche de fond : survit à la fermeture de l'appli, attend le réseau, réessaie. */
class SendJob : JobService() {
    /** Arrêt demandé pour la tâche en cours ; un par tâche, car Android peut réutiliser le même service. */
    @Volatile private var current = AtomicBoolean()

    override fun onStartJob(p: JobParameters): Boolean {
        val stopped = AtomicBoolean().also { current = it }
        // Tâche demandée par l'utilisateur : Android exige sa notification tout de suite.
        if (Build.VERSION.SDK_INT >= 34 && p.isUserInitiatedJob) {
            setNotification(p, ID, ShareToPc.notification(this, "envoi", "Envoi au PC", "Gros fichier, en direct", 0, false), JOB_END_NOTIFICATION_POLICY_REMOVE)
        }
        Thread {
            val done = ShareToPc.send(this) { stopped.get() }
            // L'annonce doit partir avant que la tâche s'arrête.
            AeriaSync.syncBlocking(this)
            if (!stopped.get()) jobFinished(p, !done)
        }.start()
        return true
    }

    override fun onStopJob(p: JobParameters): Boolean {
        current.set(true)
        return true
    }

    companion object {
        private const val ID = 2

        fun start(c: Context) {
            val js = c.getSystemService(JobScheduler::class.java) ?: return
            fun base() = JobInfo.Builder(ID, ComponentName(c, SendJob::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setBackoffCriteria(30_000, JobInfo.BACKOFF_POLICY_EXPONENTIAL)
            val big = ShareToPc.big(c)
            if (big > 0 && Build.VERSION.SDK_INT >= 34) try {
                // Android coupe les autres tâches après quelques minutes : trop court pour 1 Go.
                val job = base().setUserInitiated(true).setEstimatedNetworkBytes(0, big).build()
                if (js.schedule(job) == JobScheduler.RESULT_SUCCESS) return
            } catch (e: Exception) {
                Log.w("Aeria", "tâche longue refusée", e)
            }
            fun job(fast: Boolean) = base()
                .apply { if (fast && Build.VERSION.SDK_INT >= 31) setExpedited(true) else setPersisted(true) }
                .build()
            try {
                // Quota de tâches urgentes épuisé : tâche ordinaire.
                if (js.schedule(job(true)) != JobScheduler.RESULT_SUCCESS) js.schedule(job(false))
            } catch (e: Exception) {
                Log.w("Aeria", "envoi au PC impossible à planifier", e)
            }
        }
    }
}
