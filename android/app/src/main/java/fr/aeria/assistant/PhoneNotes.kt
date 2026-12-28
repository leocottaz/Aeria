package fr.aeria.assistant

import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Build
import android.os.PowerManager
import android.provider.Telephony
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Base64
import android.util.Log
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.util.concurrent.Executors

/**
 * Notifications du téléphone et codes reçus, montrés sur le PC. Ils passent par le canal éphémère du relais
 * (`server/src/live.rs`), chiffrés : rien n'est gardé, ni là-bas ni ici, et le journal du téléphone n'en dit rien.
 *
 * Vers le PC : `{"do": "note", "id", "t", "app", "pkg", "title", "text", "icon", "code", "hidden"}` puis `{"do": "gone", "id", "t"}`
 * si elle a disparu. `hidden` : Android a masqué un message qui contient sans doute un code. Du PC : `{"do": "close", "id", "t"}`.
 */
object PhoneNotes {
    private const val TAG = "Aeria"
    /** Durée de garde du relais : au-delà, le PC n'a plus rien à fermer. */
    private const val KEEP = 120_000L
    /** Aucun PC n'écoutait : les notifications ordinaires attendent ce temps avant de réessayer (les codes, jamais). */
    private const val ALONE = 60_000L
    private const val MAX_ICON = 6_000
    /** Messageries où chercher un code, en plus de l'appli SMS. */
    internal val CHATS = mutableSetOf("com.whatsapp", "com.whatsapp.w4b")

    data class Want(val codes: Boolean, val notes: Boolean, val apps: Set<String>)
    data class Note(val pkg: String, val title: String, val text: String)
    data class Out(val title: String, val text: String, val code: String? = null, val hidden: Boolean = false)

    // ------------------------------------------------------------ réglages

    private fun prefs(c: Context) = c.getSharedPreferences("phone-notes", Context.MODE_PRIVATE)
    fun want(c: Context) = prefs(c).run {
        Want(getBoolean("codes", false), getBoolean("notes", false), getStringSet("apps", null).orEmpty().toSet())
    }
    /** Rien à lire sans PC à qui l'envoyer. */
    fun on(c: Context) = want(c).run { codes || notes } && AeriaSync.account(c) != null
    fun setCodes(c: Context, on: Boolean) { prefs(c).edit().putBoolean("codes", on).apply(); wake(c) }
    fun setNotes(c: Context, on: Boolean) { prefs(c).edit().putBoolean("notes", on).apply(); wake(c) }
    fun setApp(c: Context, pkg: String, on: Boolean) =
        prefs(c).edit().putStringSet("apps", want(c).apps.let { if (on) it + pkg else it - pkg }).apply()

    /** Applis à proposer : celles qui ont déjà montré une notification, et celles déjà cochées. */
    fun apps(c: Context): List<Pair<String, String>> =
        (prefs(c).getStringSet("seen", null).orEmpty() + want(c).apps).map { it to name(c, it) }.sortedBy { it.second.lowercase() }

    @Synchronized
    private fun saw(c: Context, pkg: String) {
        val all = prefs(c).getStringSet("seen", null).orEmpty()
        if (pkg !in all) prefs(c).edit().putStringSet("seen", all + pkg).apply()
    }

    fun me(c: Context) = ComponentName(c, NoteListener::class.java)
    fun allowed(c: Context) = c.getSystemService(NotificationManager::class.java).isNotificationListenerAccessGranted(me(c))
    /** Depuis Android 15, les codes ne se lisent en clair que si Aeria est l'assistant du téléphone. */
    fun needsRole(c: Context) = Build.VERSION.SDK_INT >= 35 && want(c).codes

    /** Relie le lecteur : Android l'oublie après un nettoyage, et il se détache quand tout est coupé. */
    fun wake(c: Context) {
        if (on(c) && NoteListener.running == null && allowed(c)) runCatching { NotificationListenerService.requestRebind(me(c)) }
        if (!on(c)) NoteListener.running?.rest()
    }

    // ------------------------------------------------------------ tri

    /** Rien à montrer sur un autre écran : musique, appel ou téléchargement en cours, résumé d'un groupe, notification cachée. */
    fun quiet(flags: Int, category: String?, media: Boolean, visibility: Int): Boolean {
        val skip = Notification.FLAG_GROUP_SUMMARY or Notification.FLAG_ONGOING_EVENT or
            Notification.FLAG_FOREGROUND_SERVICE or Notification.FLAG_LOCAL_ONLY
        return flags and skip != 0 || media || visibility == Notification.VISIBILITY_SECRET ||
            category in setOf(Notification.CATEGORY_TRANSPORT, Notification.CATEGORY_PROGRESS, Notification.CATEGORY_SERVICE)
    }

    /**
     * Ce qui part au PC, ou `null`. `chat` : SMS ou WhatsApp, où l'on cherche un code. `silent` : sans son ni vibration.
     * `used` : le téléphone est en main, on y voit déjà ses notifications. `mask` : phrase d'Android à la place d'un code.
     */
    fun choose(n: Note, w: Want, chat: Boolean, silent: Boolean, used: Boolean, mask: String?): Out? {
        val masked = !mask.isNullOrEmpty() && mask in n.text
        val picked = w.notes && n.pkg in w.apps
        val (title, text) = n.title.take(120) to n.text.take(400)
        if (w.codes && chat) {
            if (masked) return Out("", "", hidden = true)
            // Le message lui-même ne part que si ses notifications sont demandées aussi.
            Core.code(n.text)?.let { return Out(title, if (picked) text else "", it) }
        }
        if (!picked || masked || silent || used || (title.isBlank() && text.isBlank())) return null
        return Out(title, text)
    }

    // ------------------------------------------------------------ envoi

    private val worker = Executors.newSingleThreadExecutor()
    /** Envoyées : contenu et heure, pour ne pas répéter une notification que l'appli met à jour. */
    private val sent = HashMap<String, Pair<Int, Long>>()
    private val icons = HashMap<String, String>()
    @Volatile private var alone = 0L
    /** Compte des essais (`NotesTrial`), à la place du vrai. */
    @Volatile internal var trial: AeriaSync.Account? = null

    private val mask by lazy {
        val r = Resources.getSystem()
        r.getIdentifier("redacted_notification_message", "string", "android").takeIf { it != 0 }?.let(r::getString)
    }

    private fun name(c: Context, pkg: String): String =
        runCatching { c.packageManager.run { getApplicationLabel(getApplicationInfo(pkg, 0)).toString() } }.getOrDefault(pkg)

    private fun chat(c: Context, pkg: String) = pkg in CHATS || pkg == runCatching { Telephony.Sms.getDefaultSmsPackage(c) }.getOrNull()

    /** Le message le plus récent d'une conversation, sinon le texte affiché. */
    private fun read(s: StatusBarNotification): Note {
        val x = s.notification.extras
        fun get(k: String) = x.getCharSequence(k)?.toString()?.trim().orEmpty()
        @Suppress("DEPRECATION")
        val last = Notification.MessagingStyle.Message.getMessagesFromBundleArray(x.getParcelableArray(Notification.EXTRA_MESSAGES)).lastOrNull()
        val text = last?.text?.toString()?.trim().orEmpty().ifEmpty { get(Notification.EXTRA_BIG_TEXT) }.ifEmpty { get(Notification.EXTRA_TEXT) }
        return Note(s.packageName, get(Notification.EXTRA_TITLE), text)
    }

    /** `silent` : importance basse ; `fresh` : elle vient d'arriver (sinon, seulement retenir son appli). */
    fun posted(c: Context, s: StatusBarNotification, silent: Boolean, fresh: Boolean) {
        val n = s.notification
        if (s.packageName == c.packageName || quiet(n.flags, n.category, n.extras.containsKey(Notification.EXTRA_MEDIA_SESSION), n.visibility)) return
        saw(c, s.packageName)
        if (!fresh) return
        val used = c.getSystemService(PowerManager::class.java).isInteractive && !c.getSystemService(KeyguardManager::class.java).isKeyguardLocked
        val out = choose(read(s), want(c), chat(c, s.packageName), silent, used, mask) ?: return
        val now = System.currentTimeMillis()
        val urgent = out.code != null || out.hidden
        synchronized(sent) {
            sent.values.removeAll { now - it.second > KEEP }
            if (sent[s.key]?.first == out.hashCode()) return
            if (!urgent && now - alone < ALONE) return
            sent[s.key] = out.hashCode() to now
        }
        val v = JSONObject().put("do", "note").put("id", s.key).put("t", now).put("pkg", s.packageName).put("app", name(c, s.packageName))
            .put("title", out.title).put("text", out.text)
        if (out.code != null) v.put("code", out.code)
        if (out.hidden) v.put("hidden", true)
        send(c, retry = urgent) { v.put("icon", icon(c, s.packageName)) }
    }

    /** Lue ou effacée ici : le PC la retire. */
    fun removed(c: Context, key: String) {
        synchronized(sent) { sent.remove(key)?.takeIf { System.currentTimeMillis() - it.second < KEEP } ?: return }
        send(c) { JSONObject().put("do", "gone").put("id", key).put("t", System.currentTimeMillis()) }
    }

    /** `retry` : un code mérite deux autres essais, le réseau se réveille parfois avec le téléphone. */
    private fun send(c: Context, retry: Boolean = false, make: () -> JSONObject) {
        val a = trial ?: AeriaSync.account(c) ?: return
        val power = c.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "aeria:notifications")
        power.acquire(30_000)
        worker.execute {
            try {
                val raw = Core.seal(a.key, aad(a), make().toString().toByteArray())
                val blob = Base64.encodeToString(raw, Base64.NO_WRAP)
                val here = try { AeriaSync.live(a, blob) } catch (e: Exception) {
                    if (!retry) throw e
                    Thread.sleep(2_000)
                    try { AeriaSync.live(a, blob) } catch (_: Exception) { Thread.sleep(5_000); AeriaSync.live(a, blob) }
                }
                alone = if (here) 0 else System.currentTimeMillis()
            } catch (e: Exception) {
                // Pas plus d'essais : dans deux minutes, elle n'aurait plus d'intérêt.
                Log.i(TAG, "notification non envoyée au PC : ${e.message}")
            } finally {
                if (power.isHeld) power.release()
            }
        }
    }

    /** Pas celle du journal : le relais ne peut pas faire passer un bloc de l'un pour un bloc de l'autre. */
    private fun aad(a: AeriaSync.Account) = "${a.space}:live"

    /** Icône de l'appli en petit PNG (Base64), vide si elle est trop lourde. */
    private fun icon(c: Context, pkg: String): String = icons.getOrPut(pkg) {
        runCatching {
            val d = c.packageManager.getApplicationIcon(pkg)
            val b = Bitmap.createBitmap(48, 48, Bitmap.Config.ARGB_8888)
            d.setBounds(0, 0, 48, 48)
            d.draw(Canvas(b))
            val png = ByteArrayOutputStream().also { b.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
            if (png.size > MAX_ICON) "" else Base64.encodeToString(png, Base64.NO_WRAP)
        }.getOrDefault("")
    }

    // ------------------------------------------------------------ réception

    /** Dernier bloc éphémère reçu. */
    @Volatile var cursor = 0L
        private set

    /** `live` d'une réponse du relais : ce que le PC demande de fermer. */
    fun receive(a: AeriaSync.Account, live: JSONObject?) {
        cursor = maxOf(cursor, live?.optLong("n") ?: return)
        val items = live.optJSONArray("items") ?: return
        for (i in 0 until items.length()) runCatching {
            val raw = Base64.decode(items.getJSONObject(i).getString("blob"), Base64.DEFAULT)
            val v = JSONObject(String(Core.open(a.key, aad(a), raw) ?: return@runCatching))
            val key = v.optString("id")
            // Seulement une notification montrée sur le PC : le reste du téléphone ne le regarde pas.
            if (v.optString("do") == "close" && synchronized(sent) { sent.remove(key) } != null) NoteListener.running?.cancelNotification(key)
        }
    }
}

/** Lecteur des notifications, relié par Android une fois l'accès donné dans ses réglages. */
class NoteListener : NotificationListenerService() {
    override fun onListenerConnected() {
        running = this
        if (!PhoneNotes.on(this)) return rest()
        runCatching { activeNotifications }.getOrNull()?.forEach { PhoneNotes.posted(this, it, silent = true, fresh = false) }
    }

    override fun onListenerDisconnected() { if (running === this) running = null }
    override fun onDestroy() { if (running === this) running = null; super.onDestroy() }

    override fun onNotificationPosted(s: StatusBarNotification, map: RankingMap) {
        val r = Ranking()
        val silent = map.getRanking(s.key, r) && r.importance < NotificationManager.IMPORTANCE_DEFAULT
        PhoneNotes.posted(this, s, silent, fresh = true)
    }

    override fun onNotificationRemoved(s: StatusBarNotification) = PhoneNotes.removed(this, s.key)

    /** Tout est coupé : Android ne nous montre plus rien. */
    fun rest() { running = null; runCatching { requestUnbind() } }

    companion object { @Volatile var running: NoteListener? = null; private set }
}
