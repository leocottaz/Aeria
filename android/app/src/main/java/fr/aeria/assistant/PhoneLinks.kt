package fr.aeria.assistant

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri

/**
 * Liens envoyés depuis la pastille du dock (« Envoyer au téléphone ») par la liste synchronisée `phoneLinks` : une
 * notification les montre, un appui les ouvre. Rien ne s'ouvre tout seul.
 */
object PhoneLinks {
    const val LIST = "phoneLinks"
    private const val CHANNEL = "liens-recus"

    /** Seulement des pages web : jamais d'adresse qui lancerait une autre appli. */
    fun valid(url: String): Boolean =
        url.length <= 2000 && (url.startsWith("https://") || url.startsWith("http://")) && url.none { it.isWhitespace() || it.isISOControl() }

    /** Nom du site, pour le titre. */
    fun site(url: String): String =
        url.substringAfter("://").takeWhile { it !in "/?#" }.substringAfterLast('@').substringBefore(':').removePrefix("www.")

    @Synchronized
    fun show(c: Context) {
        val nm = c.getSystemService(NotificationManager::class.java)
        // Notifications coupées : le lien attend dans la liste, il n'est pas perdu.
        if (!nm.areNotificationsEnabled()) return
        val list = AeriaSync.load(c, LIST)
        for (i in 0 until list.length()) {
            val l = list.optJSONObject(i) ?: continue
            val (id, url) = l.optString("id") to l.optString("url")
            if (valid(url)) notify(c, nm, id, url)
            AeriaSync.remove(c, LIST, id)
        }
    }

    private fun notify(c: Context, nm: NotificationManager, id: String, url: String) {
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Liens reçus", NotificationManager.IMPORTANCE_HIGH).apply {
            description = "Liens envoyés depuis le PC"
        })
        val code = "lien$id".hashCode()
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val open = PendingIntent.getActivity(c, code, Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), flags)
        nm.notify(code, Notification.Builder(c, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_menu_share)
            .setColor(AeriaStyle.accent(c))
            .setContentTitle("Lien du PC · ${site(url)}")
            .setContentText(url)
            .setStyle(Notification.BigTextStyle().bigText(url))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build())
    }
}
