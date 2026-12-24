package fr.aeria.assistant

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import java.net.URLDecoder

/**
 * Liens, numéros et adresses envoyés depuis la pastille du dock par la liste synchronisée `phoneLinks` : une
 * notification les montre, un appui les ouvre. Rien ne s'ouvre tout seul, et aucun appel ni message ne part sans
 * l'appli Téléphone ou Messages.
 */
object PhoneLinks {
    const val LIST = "phoneLinks"
    private const val CHANNEL = "liens-recus"

    enum class Kind { WEB, CALL, SMS, PLACE }

    private val NUMBER = Regex("\\+?[0-9]{3,15}")
    private val PLACE = Regex("geo:0,0\\?q=[A-Za-z0-9%._~-]{1,600}")

    /** Ce qu'on accepte d'ouvrir ; le reste est ignoré. Un numéro n'a que des chiffres : ni code USSD, ni suite cachée. */
    fun kind(url: String): Kind? = when {
        valid(url) -> Kind.WEB
        url.startsWith("tel:") && NUMBER.matches(url.substringAfter(':')) -> Kind.CALL
        url.startsWith("smsto:") && NUMBER.matches(url.substringAfter(':')) -> Kind.SMS
        PLACE.matches(url) -> Kind.PLACE
        else -> null
    }

    /** Titre et texte de la notification. */
    fun label(kind: Kind, url: String): Pair<String, String> = when (kind) {
        Kind.WEB -> "Lien du PC · ${site(url)}" to url
        Kind.CALL -> "Appeler le ${number(url)}" to "Numéro envoyé du PC"
        Kind.SMS -> "Écrire au ${number(url)}" to "Numéro envoyé du PC"
        Kind.PLACE -> "Adresse du PC" to runCatching { URLDecoder.decode(url.substringAfter("q="), "UTF-8") }.getOrDefault("")
    }

    /** « 06 39 98 12 34 » ; un numéro international reste tel quel. */
    private fun number(url: String): String {
        val n = url.substringAfter(':')
        return if (n.length == 10 && n[0] == '0') n.chunked(2).joinToString(" ") else n
    }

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
            kind(url)?.let { notify(c, nm, id, it, url) }
            AeriaSync.remove(c, LIST, id)
        }
    }

    private fun notify(c: Context, nm: NotificationManager, id: String, kind: Kind, url: String) {
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Liens reçus", NotificationManager.IMPORTANCE_HIGH).apply {
            description = "Liens, numéros et adresses envoyés depuis le PC"
        })
        val code = "lien$id".hashCode()
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val action = when (kind) {
            Kind.CALL -> Intent.ACTION_DIAL
            Kind.SMS -> Intent.ACTION_SENDTO
            else -> Intent.ACTION_VIEW
        }
        val open = PendingIntent.getActivity(c, code, Intent(action, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), flags)
        val (title, text) = label(kind, url)
        nm.notify(code, Notification.Builder(c, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_menu_share)
            .setColor(AeriaStyle.accent(c))
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build())
    }
}
