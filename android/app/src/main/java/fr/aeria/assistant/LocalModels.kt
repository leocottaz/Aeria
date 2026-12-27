package fr.aeria.assistant

import android.app.DownloadManager
import android.content.Context
import android.net.Uri
import java.io.File

/**
 * Modèles de langue qu'on peut télécharger pour répondre sur le téléphone (LiteRT-LM, `.litertlm`),
 * du plus léger au plus fort. Fichiers publics de huggingface.co/litert-community.
 */
object LocalModels {
    class Model(
        val id: String,
        /** Compromis affiché : Léger, Équilibré… */
        val tier: String,
        val name: String,
        val about: String,
        val repo: String,
        /** Version exacte du dépôt : un fichier remplacé là-bas n'arrive jamais ici sans qu'on le décide. */
        val rev: String,
        val file: String,
        val bytes: Long,
    ) {
        val url get() = "https://huggingface.co/$repo/resolve/$rev/$file"
    }

    val ALL = listOf(
        Model("lfm-1.2b", "Léger", "LFM2.5 1.2B", "Très rapide, correct pour les actions simples.",
            "litert-community/LFM2.5-1.2B-Instruct", "67763498b4299e912a83984906c3a7f54e5256ef",
            "LFM2.5-1.2B-Instruct_int8_v0200.litertlm", 1_248_985_088),
        Model("lfm-2.6b", "Équilibré", "LFM2.5 2.6B", "Rapide, bon compromis, suit bien les consignes.",
            "litert-community/LFM2.5-2.6B", "4480142079098d6e87d8ae0deea6a94638dc2a7c",
            "LFM2.5-2.6B_int4_v0200.litertlm", 1_670_201_344),
        Model("gemma-e2b", "Recommandé", "Gemma 4 E2B", "Rapide et bon en français.",
            "litert-community/gemma-4-E2B-it-litert-lm", "c6a1202a829ddd234650c1adaebfa7215c935c8b",
            "gemma-4-E2B-it.litertlm", 2_481_831_936),
        Model("gemma-e4b", "Maximum", "Gemma 4 E4B", "Le meilleur des petits modèles ; plus lent, chauffe plus.",
            "litert-community/gemma-4-E4B-it-litert-lm", "b36a48015f01c40eb6f973fc4dd3b7e67d1f734e",
            "gemma-4-E4B-it.litertlm", 3_486_040_064),
    )

    fun byId(id: String?) = ALL.firstOrNull { it.id == id }

    private fun prefs(c: Context) = c.getSharedPreferences("local", Context.MODE_PRIVATE)

    fun dir(c: Context): File = File(c.getExternalFilesDir(null) ?: c.filesDir, "models").apply { mkdirs() }
    fun file(c: Context, m: Model) = File(dir(c), m.file)

    /** Modèle complet sur le téléphone. */
    fun ready(c: Context, m: Model) = downloadId(c, m) == 0L && file(c, m).length() == m.bytes

    /** Modèle choisi pour répondre, s'il est prêt. */
    fun selected(c: Context): Model? = byId(prefs(c).getString("model", null))?.takeIf { ready(c, it) }
        ?: ALL.lastOrNull { ready(c, it) }

    fun select(c: Context, m: Model) = prefs(c).edit().putString("model", m.id).apply()

    fun wifiOnly(c: Context) = prefs(c).getBoolean("wifiOnly", true)
    fun setWifiOnly(c: Context, on: Boolean) = prefs(c).edit().putBoolean("wifiOnly", on).apply()

    // ------------------------------------------------------------ téléchargement

    private fun dm(c: Context) = c.getSystemService(DownloadManager::class.java)
    private fun downloadId(c: Context, m: Model) = prefs(c).getLong("dl_${m.id}", 0L)

    fun download(c: Context, m: Model) {
        if (downloadId(c, m) != 0L) return
        file(c, m).delete()
        val r = DownloadManager.Request(Uri.parse(m.url))
            .setTitle("Aeria : ${m.name}")
            .setDescription("Modèle pour répondre sur le téléphone")
            .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE)
            .setDestinationUri(Uri.fromFile(file(c, m)))
            .setAllowedOverMetered(!wifiOnly(c))
            .setAllowedOverRoaming(false)
        val id = dm(c).enqueue(r)
        prefs(c).edit().putLong("dl_${m.id}", id).apply()
    }

    fun cancel(c: Context, m: Model) {
        val id = downloadId(c, m)
        if (id != 0L) dm(c).remove(id)
        prefs(c).edit().remove("dl_${m.id}").apply()
        file(c, m).delete()
    }

    fun delete(c: Context, m: Model) {
        cancel(c, m)
        LocalAssistant.release(m)
    }

    /** État d'un téléchargement en cours : (octets reçus, en attente du Wi-Fi), ou null s'il n'y en a pas.
     *  Un téléchargement fini ou raté est soldé ici ; `error` reçoit le message d'échec. */
    fun progress(c: Context, m: Model, error: (String) -> Unit = {}): Pair<Long, Boolean>? {
        val id = downloadId(c, m)
        if (id == 0L) return null
        dm(c).query(DownloadManager.Query().setFilterById(id))?.use { cur ->
            if (!cur.moveToFirst()) {
                prefs(c).edit().remove("dl_${m.id}").apply()
                return null
            }
            val status = cur.getInt(cur.getColumnIndexOrThrow(DownloadManager.COLUMN_STATUS))
            val got = cur.getLong(cur.getColumnIndexOrThrow(DownloadManager.COLUMN_BYTES_DOWNLOADED_SO_FAR))
            val reason = cur.getInt(cur.getColumnIndexOrThrow(DownloadManager.COLUMN_REASON))
            when (status) {
                DownloadManager.STATUS_SUCCESSFUL -> {
                    prefs(c).edit().remove("dl_${m.id}").apply()
                    if (file(c, m).length() != m.bytes) {
                        file(c, m).delete()
                        error("Le fichier de ${m.name} est incomplet : relance le téléchargement.")
                    } else if (byId(prefs(c).getString("model", null))?.let { ready(c, it) } != true) {
                        select(c, m)
                    }
                    return null
                }
                DownloadManager.STATUS_FAILED -> {
                    cancel(c, m)
                    error("Le téléchargement de ${m.name} a échoué (code $reason).")
                    return null
                }
            }
            val wifi = status == DownloadManager.STATUS_PAUSED && reason == DownloadManager.PAUSED_QUEUED_FOR_WIFI
            return got to wifi
        }
        return null
    }

    fun anyDownloading(c: Context) = ALL.any { downloadId(c, it) != 0L }

    fun size(bytes: Long) = if (bytes >= 1_000_000_000) "%.1f Go".format(bytes / 1e9) else "${bytes / 1_000_000} Mo"
}
