package fr.aeria.assistant

import android.app.Activity
import android.app.Dialog
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.WindowManager
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Space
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

    /** La feuille « Mon PC ». */
    fun show(a: Activity) {
        val d = Dialog(a, R.style.AeriaShare)
        val main = Handler(Looper.getMainLooper())
        val body = LinearLayout(a).apply { orientation = LinearLayout.VERTICAL; layoutParams = Ui.params(a) }
        val said = Ui.text(a, "", 13f, 1).apply { layoutParams = Ui.params(a, top = 12f); visibility = View.GONE }
        var waiting: String? = null
        var done = ""
        var shown = ""

        fun say(s: String) { said.text = s; said.visibility = View.VISIBLE }
        fun fill() {
            val pcs = shown(pcs(AeriaSync.load(a, PCS)), System.currentTimeMillis())
            val modes = modes(AeriaSync.load(a, "modes"))
            // La synchro prévient souvent : on ne redessine que si quelque chose a changé.
            val now = "$pcs $modes ${waiting != null}"
            if (now == shown) return
            shown = now
            body.removeAllViews()
            fun send(pc: Pc, what: String, mode: String, ok: String) {
                if (waiting != null) return
                val t = System.currentTimeMillis()
                val id = AeriaSync.uid()
                waiting = id
                done = ok
                AeriaSync.add(a, LIST, order(id, pc.id, what, mode, t), t - DAY)
                say("Envoi à ${pc.name}…")
                fill()
                main.postDelayed({
                    if (waiting == id) {
                        waiting = null
                        AeriaSync.remove(a, LIST, id)
                        say(if (AeriaSync.online == false) "Pas de connexion au serveur : rien n'a été fait."
                            else "${pc.name} ne répond pas : vérifie qu'il est allumé, avec Aeria à jour.")
                        fill()
                    }
                }, WAIT)
            }
            fun button(label: String, primary: Boolean = false, tap: () -> Unit) = Ui.button(a, label, primary, tap).apply {
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.END
                isEnabled = waiting == null
                alpha = if (isEnabled) 1f else 0.5f
            }
            for ((i, pc) in pcs.withIndex()) {
                body.addView(Ui.heading(a, pc.name).apply { layoutParams = Ui.params(a, top = if (i > 0) 22f else 0f) })
                if (pc.off) {
                    body.addView(Ui.text(a, "Commandes coupées sur ce PC (Réglages › Compte › Obéir au téléphone).", 13f, 2)
                        .apply { layoutParams = Ui.params(a, top = 6f) })
                    continue
                }
                body.addView(Ui.even(a, 12f, button("Verrouiller") { send(pc, "lock", "", "${pc.name} : verrouillage demandé ✓") }))
                body.addView(Ui.text(a, when {
                    modes.isEmpty() -> "Crée des modes sur le PC (Réglages › Modes) pour les démarrer d'ici."
                    modes.any { it.first == pc.mode } -> "Modes · appuie sur celui en cours pour l'arrêter"
                    else -> "Modes"
                }, 13f, 2)
                    .apply { layoutParams = Ui.params(a, top = 14f) })
                for (two in modes.chunked(2)) {
                    val cells: List<View> = two.map { (id, name) ->
                        if (id == pc.mode) button("■ $name", primary = true) { send(pc, "stop", id, "Mode « $name » arrêté ✓") }
                        else button(name) { send(pc, "mode", id, "Mode « $name » démarré ✓") }
                    }
                    body.addView(Ui.even(a, 8f, *(if (cells.size == 2) cells else cells + Space(a)).toTypedArray()))
                }
            }
        }
        val changed: () -> Unit = {
            val id = waiting
            if (id != null && PhoneChat.find(AeriaSync.load(a, LIST), id) == null) { waiting = null; say(done) }
            fill()
        }
        // Beaucoup de modes : la liste défile, la réponse reste visible dessous.
        val list = ScrollView(a).apply { isVerticalScrollBarEnabled = false; addView(body) }
        val sheet = Ui.card(a, 0f).apply { addView(list, Ui.params(a, weight = 1f)); addView(said) }
        d.setContentView(Ui.sheet(a, sheet) { d.dismiss() })
        d.window?.setLayout(WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT)
        d.setOnDismissListener { AeriaSync.offChange(changed) }
        AeriaSync.onChange(changed)
        fill()
        d.show()
    }
}
