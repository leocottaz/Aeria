package fr.aeria.assistant

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.text.format.Formatter
import android.util.Log
import android.webkit.MimeTypeMap
import android.widget.Toast
import org.json.JSONObject
import java.io.IOException

/**
 * Fichiers envoyés depuis le dock (zone « Envoyer au téléphone ») : la liste synchronisée `phoneFiles` les annonce,
 * le relais garde leurs morceaux chiffrés (`relay.rs`). On les range dans Téléchargements/Aeria, puis on les retire de
 * la liste et du relais.
 */
object PhoneFiles {
    private const val TAG = "Aeria"
    private const val LIST = "phoneFiles"
    /** Importance haute (bandeau) ; Android ne laisse pas changer celle d'un canal existant, d'où un nouveau nom. */
    private const val CHANNEL = "fichiers-recus"
    private const val OLD_CHANNEL = "fichiers"
    private const val GROUP = "fr.aeria.assistant.FICHIERS"
    /** Morceaux par fichier au plus, comme le relais. */
    private const val MAX_PARTS = 64

    /** Fichier absent du relais ou illisible : inutile de réessayer. */
    class Lost(msg: String) : Exception(msg)

    /** Essais ratés : identifiant → nombre, et heure du prochain essai. */
    private val failed = mutableMapOf<String, Pair<Int, Long>>()

    /** Nom sans chemin ni caractère de contrôle. */
    fun safeName(name: String): String {
        // Invisibles, ils changent le sens de lecture : « fdp.apk » se lirait « kpa.pdf ».
        fun hidden(ch: Char) = ch == '\u061C' || ch in '\u200B'..'\u200F' || ch in '\u202A'..'\u202E' || ch in '\u2060'..'\u2069' || ch == '\uFEFF'
        val n = name.substringAfterLast('/').substringAfterLast('\\').filter { !it.isISOControl() && !hidden(it) }.trim()
        return if (n.isEmpty() || n.all { it == '.' }) "fichier" else n
    }

    /** Donnée associée d'un morceau (`part_aad` du dock). */
    fun aad(space: String, id: String, n: Int) = "$space:$id:$n"

    /** Attente avant de réessayer après `n` échecs (ms) : 1 min, 2 min, 4 min… une heure au plus. */
    fun pause(n: Int): Long = minOf(60_000L shl minOf(n - 1, 10), 3_600_000L)

    /** Récupère ce qui attend. Bloquant ; un seul à la fois, la liste est relue à chaque appel. */
    @Synchronized
    fun fetch(c: Context) {
        val a = AeriaSync.account(c) ?: return
        val list = AeriaSync.load(c, LIST)
        for (i in 0 until list.length()) {
            val f = list.optJSONObject(i) ?: continue
            val id = f.optString("id")
            if ((failed[id]?.second ?: 0) > System.currentTimeMillis()) continue
            val name = safeName(f.optString("name"))
            try {
                val uri = save(c, a, f, id, name)
                received(c, id, name, f.optLong("size"), uri)
            } catch (e: Lost) {
                Log.w(TAG, "fichier perdu : ${e.message}")
                lost(c, id, name, e.message ?: "fichier illisible")
            } catch (e: Exception) {
                // Réseau coupé, téléphone plein… : il reste sur le relais, on réessaiera.
                val n = (failed[id]?.first ?: 0) + 1
                failed[id] = n to System.currentTimeMillis() + pause(n)
                Log.w(TAG, "fichier en attente (essai $n)", e)
                continue
            }
            failed.remove(id)
            AeriaSync.remove(c, LIST, id)
            try { AeriaSync.dropFile(a, id) } catch (e: Exception) { Log.i(TAG, "relais non vidé : ${e.message}") }
        }
    }

    private fun mime(name: String): String =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

    /** Réserve un fichier dans Téléchargements/Aeria ; invisible des autres applis jusqu'à `finish`. */
    fun place(c: Context, name: String): Uri = c.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, ContentValues().apply {
        put(MediaStore.Downloads.DISPLAY_NAME, name)
        put(MediaStore.Downloads.MIME_TYPE, mime(name))
        put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/Aeria")
        put(MediaStore.Downloads.IS_PENDING, 1)
    }) ?: throw IOException("Téléchargements inaccessible")

    fun finish(c: Context, uri: Uri) {
        c.contentResolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
    }

    private fun save(c: Context, a: AeriaSync.Account, f: JSONObject, id: String, name: String): Uri {
        val parts = f.optInt("parts")
        if (parts !in 1..MAX_PARTS || !id.all { it in '0'..'9' || it in 'a'..'f' }) throw Lost("annonce illisible")
        val r = c.contentResolver
        val uri = place(c, name)
        try {
            var size = 0L
            (r.openOutputStream(uri) ?: throw IOException("écriture impossible")).use { out ->
                for (n in 0 until parts) {
                    val plain = AeriaSync.filePart(a, id, n)
                    out.write(plain)
                    size += plain.size
                }
            }
            if (size != f.optLong("size")) throw Lost("fichier incomplet")
            finish(c, uri)
            return uri
        } catch (e: Exception) {
            r.delete(uri, null, null)
            throw e
        }
    }

    // ------------------------------------------------------------ notifications

    private fun manager(c: Context): NotificationManager = c.getSystemService(NotificationManager::class.java).also {
        it.deleteNotificationChannel(OLD_CHANNEL)
        it.createNotificationChannel(NotificationChannel(CHANNEL, "Fichiers reçus", NotificationManager.IMPORTANCE_HIGH).apply {
            description = "Fichiers envoyés depuis le PC"
        })
    }

    private fun builder(c: Context, icon: Int) = Notification.Builder(c, CHANNEL)
        .setSmallIcon(icon)
        .setColor(AeriaStyle.accent(c))
        .setGroup(GROUP)
        .setGroupAlertBehavior(Notification.GROUP_ALERT_CHILDREN)
        .setAutoCancel(true)

    private fun screen(c: Context, code: Int, i: Intent) =
        PendingIntent.getActivity(c, code, i, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)

    /** « Fichier reçu » : toucher l'ouvre, « Partager » l'envoie ailleurs ; une image se voit dans la notification. */
    fun received(c: Context, id: String, name: String, size: Long, uri: Uri) {
        val type = c.contentResolver.getType(uri) ?: mime(name)
        val text = "$name · ${Formatter.formatShortFileSize(c, size)}"
        val open = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        send.clipData = ClipData.newRawUri(name, uri)
        val share = Intent.createChooser(send, name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val b = builder(c, android.R.drawable.stat_sys_download_done)
            .setContentTitle("Fichier reçu")
            .setContentText(text)
            .setSubText("Téléchargements/Aeria")
            .setContentIntent(screen(c, id.hashCode(), open))
            .addAction(Notification.Action.Builder(null, "Ouvrir", screen(c, id.hashCode(), open)).build())
            .addAction(Notification.Action.Builder(null, "Partager", screen(c, ("partager$id").hashCode(), share)).build())
        val image = if (type.startsWith("image/")) preview(c, uri) else null
        if (image == null) b.setStyle(Notification.BigTextStyle().bigText(text))
        else b.setLargeIcon(image).setStyle(Notification.BigPictureStyle().bigPicture(image).bigLargeIcon(null as Bitmap?).setSummaryText(text))
        post(c, id, b, "Fichier reçu : $name")
    }

    fun lost(c: Context, id: String, name: String, why: String) {
        val text = "$name : $why"
        val b = builder(c, android.R.drawable.stat_notify_error)
            .setContentTitle("Fichier non reçu")
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setContentIntent(screen(c, id.hashCode(), Intent(c, MainActivity::class.java)))
        post(c, id, b, "Fichier non reçu : $text")
    }

    private fun post(c: Context, id: String, b: Notification.Builder, toast: String) {
        val nm = manager(c)
        if (!nm.areNotificationsEnabled()) {
            Handler(Looper.getMainLooper()).post { Toast.makeText(c, toast, Toast.LENGTH_LONG).show() }
            return
        }
        nm.notify(id.hashCode(), b.build())
        // Plusieurs fichiers : regroupés sous une seule ligne.
        val summary = GROUP.hashCode()
        val others = nm.activeNotifications.count { it.notification.group == GROUP && it.id != summary && it.id != id.hashCode() }
        if (others > 0) nm.notify(summary, builder(c, android.R.drawable.stat_sys_download_done)
            .setContentTitle("Fichiers reçus")
            .setContentText("${others + 1} fichiers envoyés depuis le PC")
            .setGroupSummary(true)
            .build())
    }

    /** Image réduite (une photo entière ne tient pas dans une notification) ; `null` si elle est illisible. */
    private fun preview(c: Context, uri: Uri): Bitmap? = try {
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(c.contentResolver, uri)) { d, info, _ ->
            d.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val k = minOf(1f, 1024f / maxOf(info.size.width, info.size.height))
            d.setTargetSize(maxOf(1, (info.size.width * k).toInt()), maxOf(1, (info.size.height * k).toInt()))
        }
    } catch (e: Exception) {
        Log.i(TAG, "pas d'aperçu : ${e.message}")
        null
    }
}
