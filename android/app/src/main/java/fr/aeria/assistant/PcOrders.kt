package fr.aeria.assistant

import android.app.Activity
import android.app.Dialog
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.WindowManager
import android.widget.LinearLayout
import android.widget.ScrollView
import org.json.JSONArray
import org.json.JSONObject

/**
 * Commander le PC : le verrouiller, démarrer ou arrêter un de ses modes. Un ordre est un élément de la liste
 * synchronisée `pcOrders`, que le PC retire en l'exécutant (`ui/orders.rs`) : sa disparition est la réponse.
 */
object PcOrders {
    const val LIST = "pcOrders"
    const val PCS = "pcs"
    /** Sans réponse au bout de ce temps, l'ordre est retiré : il ne doit pas s'exécuter bien plus tard. */
    private const val WAIT = 12_000L
    private const val DAY = 86_400_000L

    /** Un PC du compte ; `id` vide : aucun ne s'est encore décrit, l'ordre part à celui qui l'entend. */
    data class Pc(val id: String, val name: String, val mode: String = "", val off: Boolean = false, val at: Long = 0)

    /** PC à montrer, par nom (l'ordre ne bouge pas sous le doigt) ; ceux éteints depuis une semaine sont passés sous silence. */
    fun shown(all: List<Pc>, now: Long): List<Pc> =
        all.filter { it.id.isNotEmpty() && now - it.at < 7 * DAY }
            .map { it.copy(name = it.name.trim().ifEmpty { "PC" }.take(40), at = 0) }
            .sortedWith(compareBy({ it.name }, { it.id }))
            .ifEmpty { listOf(Pc("", "Ton PC")) }

    private fun pcs(a: JSONArray): List<Pc> = (0 until a.length()).mapNotNull { a.optJSONObject(it) }
        .map { Pc(it.optString("id"), it.optString("name"), it.optString("mode"), it.optBoolean("off"), it.optLong("at")) }

    /** Modes du PC : id et nom. */
    private fun modes(a: JSONArray): List<Pair<String, String>> =
        (0 until a.length()).mapNotNull { a.optJSONObject(it) }.filter { it.optString("id").isNotEmpty() }
            .map { it.optString("id") to it.optString("name").trim().ifEmpty { "Mode" }.take(40) }

    private fun order(id: String, pc: String, what: String, mode: String, now: Long): JSONObject =
        JSONObject().put("id", id).put("do", what).put("mode", mode).put("pc", pc).put("created", now)

    /** Pour l'accueil : nom du PC, et ce qu'il fait ou ce qu'on peut lui demander. */
    fun summary(a: Activity): Pair<String, String> {
        val pcs = shown(pcs(AeriaSync.load(a, PCS)), System.currentTimeMillis())
        val on = modes(AeriaSync.load(a, "modes")).firstOrNull { m -> pcs.any { it.mode == m.first } }?.second
        return (if (pcs.size == 1) pcs[0].name else "Mes ${pcs.size} PC") to (if (on != null) "Mode « $on » en cours" else "Verrouiller, démarrer un mode")
    }

    /** La feuille « Mon PC ». */
    fun show(a: Activity) {
        val d = Dialog(a, R.style.AeriaShare)
        val accent = AeriaStyle.accent(a)
        val main = Handler(Looper.getMainLooper())
        val body = LinearLayout(a).apply { orientation = LinearLayout.VERTICAL; layoutParams = Ui.params(a) }
        val said = Ui.text(a, "", 13.5f, 1).apply { layoutParams = Ui.params(a, top = 14f); gravity = Gravity.CENTER; visibility = View.GONE }
        var waiting: String? = null
        /** Ligne touchée : c'est elle qui montre l'attente. */
        var busy = ""
        var done = ""
        var shown = ""

        fun say(s: String, color: Int = a.getColor(R.color.aeria_fg2)) { said.text = s; said.setTextColor(color); said.visibility = View.VISIBLE }
        fun fill() {
            val pcs = shown(pcs(AeriaSync.load(a, PCS)), System.currentTimeMillis())
            val modes = modes(AeriaSync.load(a, "modes"))
            // La synchro prévient souvent : on ne redessine que si quelque chose a changé.
            val now = "$pcs $modes ${waiting != null}"
            if (now == shown) return
            shown = now
            fun send(pc: Pc, what: String, mode: String, ok: String) {
                if (waiting != null) return
                val t = System.currentTimeMillis()
                val id = AeriaSync.uid()
                waiting = id
                busy = "${pc.id}/$what/$mode"
                done = ok
                AeriaSync.add(a, LIST, order(id, pc.id, what, mode, t), t - DAY)
                say("Envoi à ${pc.name}…")
                fill()
                main.postDelayed({
                    if (waiting == id) {
                        waiting = null
                        AeriaSync.remove(a, LIST, id)
                        say(if (AeriaSync.online == false) "Pas de connexion au serveur : rien n'a été fait."
                            else "${pc.name} ne répond pas : vérifie qu'il est allumé, avec Aeria à jour.", AeriaStyle.RED)
                        fill()
                    }
                }, WAIT)
            }
            /** Une commande : ce qu'elle fait en toutes lettres, et son état à droite. */
            fun row(key: String, icon: Int, title: String, sub: String?, on: Boolean, end: View?, tap: () -> Unit) = LinearLayout(a).apply {
                tag = key.replace("/stop/", "/mode/")
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = Ui.dp(a, 60f)
                setPadding(Ui.dp(a, 12f), Ui.dp(a, 10f), Ui.dp(a, 16f), Ui.dp(a, 10f))
                background = AeriaStyle.glass(a, 18f, if (on) AeriaStyle.fade(accent, 0.22f) else null)
                layoutParams = Ui.params(a, top = 8f)
                addView(Ui.disc(a, icon, accent, full = on))
                addView(LinearLayout(a).apply {
                    orientation = LinearLayout.VERTICAL
                    addView(Ui.text(a, title, 15.5f).apply { maxLines = 2; ellipsize = TextUtils.TruncateAt.END })
                    if (sub != null) addView(Ui.text(a, sub, 13f, 1).apply { if (on) setTextColor(accent) })
                }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f).apply { marginStart = Ui.dp(a, 12f); marginEnd = Ui.dp(a, 10f) })
                val mine = waiting != null && busy == key
                if (mine) addView(DotsView(a)) else if (end != null) addView(end)
                alpha = if (waiting == null || mine) 1f else 0.45f
                contentDescription = listOfNotNull(title, sub).joinToString(", ")
                if (waiting == null) { Ui.press(this); setOnClickListener { performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP); tap() } }
            }
            Flow.change(body) {
                body.removeAllViews()
                for ((i, pc) in pcs.withIndex()) {
                    val on = modes.firstOrNull { it.first == pc.mode }
                    body.addView(LinearLayout(a).apply {
                        tag = "pc:${pc.id}"
                        gravity = Gravity.CENTER_VERTICAL
                        layoutParams = Ui.params(a, top = if (i > 0) 26f else 0f)
                        addView(Ui.disc(a, R.drawable.l_monitor, accent, size = 44f))
                        addView(LinearLayout(a).apply {
                            orientation = LinearLayout.VERTICAL
                            addView(Ui.heading(a, pc.name))
                            addView(Ui.text(a, when {
                                pc.off -> "Commandes coupées"
                                on != null -> "Mode « ${on.second} » en cours"
                                else -> "Aucun mode en cours"
                            }, 13.5f, 1))
                        }, LinearLayout.LayoutParams(0, Ui.WRAP, 1f).apply { marginStart = Ui.dp(a, 14f) })
                    })
                    if (pc.off) {
                        body.addView(Ui.text(a, "Pour les rétablir, sur ce PC : Réglages › Compte › Obéir au téléphone.", 13.5f, 1).apply { layoutParams = Ui.params(a, top = 12f) })
                        continue
                    }
                    body.addView(row("${pc.id}/lock/", R.drawable.l_lock, "Verrouiller", "Tes applis restent ouvertes", false, null) {
                        send(pc, "lock", "", "${pc.name} : verrouillage demandé ✓")
                    }.apply { (layoutParams as LinearLayout.LayoutParams).topMargin = Ui.dp(a, 16f) })
                    body.addView(Ui.section(a, "Modes", R.drawable.l_routine, top = 20f).apply { tag = "modes:${pc.id}" })
                    if (modes.isEmpty()) body.addView(Ui.text(a, "Crée des modes sur le PC (Réglages › Modes) pour les démarrer d'ici.", 13.5f, 1).apply { layoutParams = Ui.params(a, top = 8f) })
                    for ((id, name) in modes) {
                        val now = id == pc.mode
                        body.addView(if (now) row("${pc.id}/stop/$id", R.drawable.l_routine, name, "En cours", true,
                            Ui.text(a, "Arrêter", 14f, bold = true).apply { setTextColor(accent) }) { send(pc, "stop", id, "Mode « $name » arrêté ✓") }
                        else row("${pc.id}/mode/$id", R.drawable.l_routine, name, null, false,
                            Ui.icon(a, R.drawable.l_play, a.getColor(R.color.aeria_fg3), 16f)) { send(pc, "mode", id, "Mode « $name » démarré ✓") })
                    }
                }
            }
        }
        val changed: () -> Unit = {
            val id = waiting
            if (id != null && PhoneChat.find(AeriaSync.load(a, LIST), id) == null) { waiting = null; say(done, AeriaStyle.GREEN) }
            fill()
        }
        // Beaucoup de modes : la liste défile, la réponse reste visible dessous.
        val list = ScrollView(a).apply { isVerticalScrollBarEnabled = false; addView(body) }
        val sheet = Ui.sheetCard(a).apply { addView(list, Ui.params(a, weight = 1f)); addView(said) }
        d.setContentView(Ui.sheet(a, sheet) { d.dismiss() })
        d.window?.setLayout(WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT)
        d.setOnDismissListener { AeriaSync.offChange(changed) }
        AeriaSync.onChange(changed)
        fill()
        d.show()
    }
}
