package fr.aeria.assistant

import android.content.Context
import android.graphics.Typeface
import android.text.SpannableStringBuilder
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import org.json.JSONArray
import org.json.JSONObject

/**
 * Conversation avec Aeria par le PC : liste synchronisée `phoneChat` (voir `src/remote.rs` côté dock).
 * Partagée par l'onglet Chat et le panneau d'assistant.
 */
object PhoneChat {
    /** Texte de l'écran joint à une question : au plus ce nombre de caractères. */
    private const val SCREEN_MAX = 4000

    fun conv(c: Context): String {
        val p = c.getSharedPreferences("ui", Context.MODE_PRIVATE)
        return p.getString("conv", null) ?: AeriaSync.uid().also { p.edit().putString("conv", it).apply() }
    }

    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    /** En mode « Auto », le téléphone répond si le PC n'a rien commencé après ce délai. */
    private const val PC_WAIT_MS = 8_000L

    fun find(a: JSONArray, id: String): JSONObject? =
        (0 until a.length()).asSequence().mapNotNull { a.optJSONObject(it) }.firstOrNull { it.optString("id") == id }

    /** Modifie la conversation (depuis n'importe quel fil) et prévient les écrans. */
    fun edit(c: Context, f: (JSONArray) -> Unit) {
        synchronized(AeriaSync) {
            val a = AeriaSync.load(c, "phoneChat")
            f(a)
            AeriaSync.save(c, "phoneChat", a)
        }
        AeriaSync.changed()
    }

    private fun answered(c: Context, id: String): Boolean {
        val a = AeriaSync.load(c, "phoneChat")
        return (0 until a.length()).any { a.optJSONObject(it)?.let { x -> x.optString("role") == "assistant" && x.optString("to") == id } == true }
    }

    /** On peut discuter : compte relié au PC, ou modèle sur le téléphone. */
    fun available(c: Context) = AeriaSync.account(c) != null || LocalAssistant.usable(c)

    /** Qui répondra à la prochaine question, pour l'afficher. */
    fun who(c: Context): String {
        val m = LocalModels.selected(c)
        return when {
            m == null || LocalAssistant.mode(c) == "pc" -> "Ton PC répond avec Claude Code."
            LocalAssistant.mode(c) == "phone" || AeriaSync.account(c) == null -> "Réponse sur le téléphone (${m.name})."
            else -> "Ton PC répond, sinon le téléphone (${m.name})."
        }
    }

    /** Efface la conversation (sur tous les appareils) et en commence une nouvelle. */
    fun reset(c: Context) {
        LocalAssistant.stop()
        AeriaSync.save(c, "phoneChat", JSONArray())
        c.getSharedPreferences("ui", Context.MODE_PRIVATE).edit().putString("conv", AeriaSync.uid()).apply()
    }

    /** Envoie une question ; `screen` : texte lu à l'écran, joint seulement si l'utilisateur l'a demandé. */
    fun send(c: Context, text: String, screen: String? = null, app: String? = null) {
        val t = text.trim()
        if (t.isEmpty()) return
        val id = AeriaSync.uid()
        // Un lieu proche (« la pharmacie la plus proche ») ou un calcul simple : réponse immédiate sur le téléphone, qui ouvre Maps, quel que soit le mode.
        val near = screen.isNullOrBlank() && LocalAssistant.Actions.quick(t) != null
        val now = near || route(c)
        val m = JSONObject().put("id", id).put("role", "user").put("text", t).put("conv", conv(c))
            .put("created", System.currentTimeMillis())
        // Marquée dès l'envoi : le PC ne la prendra pas.
        if (now) m.put("local", true)
        if (!screen.isNullOrBlank()) {
            m.put("screen", screen.take(SCREEN_MAX))
            if (!app.isNullOrBlank()) m.put("app", app)
        }
        edit(c) { a ->
            // On garde les 60 derniers messages.
            while (a.length() >= 60) a.remove(0)
            a.put(m)
        }
        val ctx = c.applicationContext
        when {
            now -> LocalAssistant.answer(ctx, id)
            LocalAssistant.mode(c) == "auto" && LocalModels.selected(c) != null ->
                main.postDelayed({ if (!answered(ctx, id)) LocalAssistant.answer(ctx, id) }, PC_WAIT_MS)
        }
    }

    /** Le téléphone répond tout de suite : mode « Téléphone », ou « Auto » sans PC joignable. */
    private fun route(c: Context): Boolean {
        if (LocalModels.selected(c) == null) return false
        return when (LocalAssistant.mode(c)) {
            "phone" -> true
            "auto" -> AeriaSync.account(c) == null || AeriaSync.online == false
            else -> false
        }
    }

    /** Messages de la conversation en cours, chaque réponse juste après sa question (les horloges du téléphone
     *  et du PC ne sont pas d'accord : on ne trie pas les réponses par date). */
    fun ordered(c: Context): List<JSONObject> {
        val cv = conv(c)
        val a = AeriaSync.load(c, "phoneChat")
        val all = (0 until a.length()).mapNotNull { a.optJSONObject(it) }.filter { it.optString("conv") == cv }
        val replies = all.filter { it.optString("role") == "assistant" }.associateBy { it.optString("to") }
        val out = mutableListOf<JSONObject>()
        for (q in all.filter { it.optString("role") == "user" }.sortedBy { it.optLong("created") }) {
            out += q
            replies[q.optString("id")]?.let { out += it }
        }
        return out
    }

    /** Une question sans réponse depuis plus de 15 s : le PC ne l'a pas vue. */
    fun late(q: JSONObject) = System.currentTimeMillis() - q.optLong("created") > 15_000

    /** Markdown léger des réponses : **gras**, titres, puces, `code`. */
    fun markdown(s: String): CharSequence {
        val lines = s.lines().map { l ->
            val bare = l.trimStart()
            when {
                l.startsWith("### ") -> "**" + l.removePrefix("### ") + "**"
                l.startsWith("## ") -> "**" + l.removePrefix("## ") + "**"
                l.startsWith("# ") -> "**" + l.removePrefix("# ") + "**"
                bare.startsWith("- ") || bare.startsWith("* ") -> l.substring(0, l.length - bare.length) + "•  " + bare.substring(2)
                else -> l
            }
        }
        val out = SpannableStringBuilder()
        val re = Regex("\\*\\*(.+?)\\*\\*|`([^`]+)`")
        for ((i, l) in lines.withIndex()) {
            if (i > 0) out.append('\n')
            var at = 0
            for (m in re.findAll(l)) {
                out.append(l.substring(at, m.range.first))
                val start = out.length
                val bold = m.groups[1] != null
                out.append(m.groups[1]?.value ?: m.groups[2]?.value ?: "")
                out.setSpan(if (bold) StyleSpan(Typeface.BOLD) else TypefaceSpan("monospace"), start, out.length, 0)
                at = m.range.last + 1
            }
            out.append(l.substring(at))
        }
        return out
    }
}
