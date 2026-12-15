package fr.aeria.assistant

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.widget.Toast
import org.json.JSONArray
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread

/**
 * Mises à jour depuis les Releases GitHub, comme le dock (src/updater.rs) : la release `vX.Y.Z` porte
 * `Aeria-vX.Y.Z-android.apk` et son empreinte dans `SHA256SUMS`. Préversions (`-dev1`…) seulement si
 * « Versions de développement » est coché. L'APK est vérifié puis confié à `PackageInstaller` : Android
 * demande confirmation (sauf, à partir d'Android 12, quand Aeria s'est déjà mise à jour elle-même), et
 * refuse tout APK signé avec une autre clé que celle de l'appli installée.
 */
object Updater {
    private const val API = "https://api.github.com/repos/leocottaz/Aeria/releases?per_page=30"
    private const val DOWNLOAD = "https://github.com/leocottaz/Aeria/releases/download/"
    private const val MAX_APK = 400L shl 20
    private const val EVERY = 6 * 3600 * 1000L

    /** Version trouvée, plus récente que celle installée. */
    data class Found(val tag: String, val apk: String, val sums: String, val size: Long)

    @Volatile var checking = false; private set
    /** Octets reçus pendant le téléchargement, `null` hors téléchargement. */
    @Volatile var progress: Long? = null; private set
    @Volatile var error: String? = null; private set
    /** Dernière vérification manuelle sans résultat : « à jour ». */
    @Volatile var upToDate = false; private set

    private val main by lazy { Handler(Looper.getMainLooper()) }
    private fun prefs(c: Context) = c.getSharedPreferences("update", Context.MODE_PRIVATE)

    fun dev(c: Context) = prefs(c).getBoolean("dev", false)
    fun setDev(c: Context, on: Boolean) {
        prefs(c).edit().putBoolean("dev", on).putLong("last", 0).apply()
        check(c, manual = true)
    }

    /** « v1.5.0-dev2 » → 1050002, « v1.5.0 » → 1050099 ; même calcul que `versionCodeOf` (app/build.gradle.kts). */
    fun code(tag: String): Int? {
        val m = Regex("^v?(\\d{1,2})\\.(\\d{1,2})\\.(\\d{1,2})(?:-([A-Za-z0-9.]{1,20}))?$").matchEntire(tag.trim()) ?: return null
        val (a, b, c) = (1..3).map { m.groupValues[it].toInt() }
        val pre = m.groupValues[4]
        val p = if (pre.isEmpty()) 99 else (Regex("\\d+$").find(pre)?.value?.toInt() ?: 0).coerceIn(0, 98)
        return ((a * 100 + b) * 100 + c) * 100 + p
    }

    fun assetName(tag: String) = "Aeria-$tag-android.apk"

    /** Ligne « <sha256>  <nom> » de SHA256SUMS → empreinte en minuscules. */
    fun expectedHash(sums: String, file: String): String? = sums.lineSequence().map { it.trim() }.firstNotNullOfOrNull { line ->
        val hash = line.substringBefore(' ')
        val name = line.substringAfter(' ').trim().removePrefix("*")
        hash.takeIf { name == file && it.length == 64 && it.all { ch -> ch in "0123456789abcdefABCDEF" } }?.lowercase()
    }

    fun installed(c: Context): Long = try {
        c.packageManager.getPackageInfo(c.packageName, 0).longVersionCode
    } catch (_: Exception) { 0 }

    /** L'appli « Aeria dev » (build de débogage, autre applicationId) ne se met pas à jour : les APK publiés sont l'autre appli. */
    fun disabled(c: Context) = c.applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE != 0

    fun found(c: Context): Found? {
        if (disabled(c)) return null
        val p = prefs(c)
        val tag = p.getString("tag", null) ?: return null
        if ((code(tag) ?: 0) <= installed(c)) return null
        return Found(tag, p.getString("apk", "")!!, p.getString("sums", "")!!, p.getLong("size", 0))
    }

    /** Vérifie au plus toutes les 6 heures (ou tout de suite si `manual`), en fond ; l'écran est prévenu par `AeriaSync.changed()`. */
    fun check(c: Context, manual: Boolean = false) {
        val app = c.applicationContext
        if (disabled(app)) return
        val p = prefs(app)
        if (checking || progress != null) return
        if (!manual && System.currentTimeMillis() - p.getLong("last", 0) < EVERY) return
        checking = true
        if (manual) { error = null; upToDate = false }
        val dev = dev(app)
        thread(name = "aeria-update") {
            try {
                val list = JSONArray(get(API, "application/vnd.github+json").toString(Charsets.UTF_8))
                var best: Found? = null
                var bestCode = installed(app)
                for (i in 0 until list.length()) {
                    val r = list.optJSONObject(i) ?: continue
                    val tag = r.optString("tag_name")
                    val cd = code(tag) ?: continue
                    if (!tag.startsWith("v") || r.optBoolean("draft") || (tag.contains('-') && !dev) || cd <= bestCode) continue
                    val assets = r.optJSONArray("assets") ?: continue
                    var apk: Pair<String, Long>? = null
                    var sums: String? = null
                    for (j in 0 until assets.length()) {
                        val a = assets.optJSONObject(j) ?: continue
                        val url = a.optString("browser_download_url")
                        if (!url.startsWith("$DOWNLOAD$tag/")) continue
                        when (a.optString("name")) {
                            assetName(tag) -> apk = url to a.optLong("size")
                            "SHA256SUMS" -> sums = url
                        }
                    }
                    if (apk == null || sums == null || apk.second !in 1..MAX_APK) continue
                    best = Found(tag, apk.first, sums, apk.second)
                    bestCode = cd.toLong()
                }
                val e = p.edit().putLong("last", System.currentTimeMillis())
                if (best != null) e.putString("tag", best.tag).putString("apk", best.apk).putString("sums", best.sums).putLong("size", best.size)
                else e.remove("tag")
                e.apply()
                upToDate = manual && best == null
            } catch (ex: Exception) {
                if (manual) error = "GitHub injoignable"
            } finally {
                checking = false
                AeriaSync.changed()
            }
        }
    }

    /** Télécharge, vérifie l'empreinte, puis lance l'installation. */
    fun install(c: Context) {
        val f = found(c) ?: return
        // Android 8+ : l'autorisation « Installer des applis inconnues » se donne dans les réglages.
        if (!c.packageManager.canRequestPackageInstalls()) {
            Toast.makeText(c, "Autorise Aeria à installer des applis, puis reviens appuyer sur « Installer ».", Toast.LENGTH_LONG).show()
            c.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${c.packageName}"))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return
        }
        if (progress != null) return
        val app = c.applicationContext
        error = null
        progress = 0
        AeriaSync.changed()
        thread(name = "aeria-update-dl") {
            val file = File(app.cacheDir, "update.apk")
            try {
                val want = expectedHash(get(f.sums, null).toString(Charsets.UTF_8), assetName(f.tag))
                    ?: throw IllegalStateException("empreinte absente")
                val sha = MessageDigest.getInstance("SHA-256")
                var last = 0L
                download(f.apk, file) { n, chunk, len ->
                    sha.update(chunk, 0, len)
                    progress = n
                    if (n - last > 512 * 1024) { last = n; AeriaSync.changed() }
                }
                val got = sha.digest().joinToString("") { "%02x".format(it) }
                if (got != want) throw IllegalStateException("empreinte différente")
                commit(app, file)
            } catch (ex: Exception) {
                error = "Échec de la mise à jour (${ex.message ?: ex.javaClass.simpleName})"
                file.delete()
            } finally {
                progress = null
                AeriaSync.changed()
            }
        }
    }

    private fun commit(c: Context, file: File) {
        val pi = c.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(c.packageName)
            if (Build.VERSION.SDK_INT >= 31) setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val id = pi.createSession(params)
        pi.openSession(id).use { s ->
            s.openWrite("aeria.apk", 0, file.length()).use { out ->
                file.inputStream().use { it.copyTo(out) }
                s.fsync(out)
            }
            val done = PendingIntent.getBroadcast(c, 0, Intent(c, UpdateReceiver::class.java),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE)
            s.commit(done.intentSender)
        }
        file.delete()
    }

    internal fun failed(c: Context, msg: String?) {
        error = "Installation refusée" + (msg?.let { " : $it" } ?: "")
        AeriaSync.changed()
        main.post { Toast.makeText(c, error, Toast.LENGTH_LONG).show() }
    }

    private fun open(url: String, accept: String?): HttpURLConnection =
        (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 15000
            readTimeout = 30000
            instanceFollowRedirects = true
            setRequestProperty("User-Agent", "Aeria-Android")
            accept?.let { setRequestProperty("Accept", it) }
            if (responseCode !in 200..299) throw IllegalStateException("HTTP $responseCode")
        }

    private fun get(url: String, accept: String?): ByteArray {
        val conn = open(url, accept)
        try { return conn.inputStream.use { it.readBytes() } } finally { conn.disconnect() }
    }

    private fun download(url: String, to: File, step: (Long, ByteArray, Int) -> Unit) {
        val conn = open(url, null)
        try {
            conn.inputStream.use { inp ->
                to.outputStream().use { out ->
                    val buf = ByteArray(64 * 1024)
                    var n = 0L
                    while (true) {
                        val r = inp.read(buf)
                        if (r < 0) break
                        n += r
                        if (n > MAX_APK) throw IllegalStateException("fichier trop gros")
                        out.write(buf, 0, r)
                        step(n, buf, r)
                    }
                }
            }
        } finally { conn.disconnect() }
    }
}

/** Réponse de `PackageInstaller` : confirmation à demander, ou échec. Le succès remplace l'appli (rien à faire). */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        when (val status = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                val confirm = (if (Build.VERSION.SDK_INT >= 33) i.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                    else i.getParcelableExtra(Intent.EXTRA_INTENT)) ?: return
                c.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            }
            PackageInstaller.STATUS_SUCCESS -> {}
            PackageInstaller.STATUS_FAILURE_ABORTED -> Updater.failed(c, "annulée")
            else -> if (status != PackageInstaller.STATUS_SUCCESS) Updater.failed(c, i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE))
        }
    }
}
